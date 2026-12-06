use bevy::{
    camera::{CameraUpdateSystems, RenderTarget},
    ecs::query::QueryData,
    input::InputSystems,
    math::DVec2,
    prelude::*,
    ui::{DefaultUiCamera, UiSystems},
    window::{PrimaryWindow, WindowRef},
};
use bevy_terminal_ratatui::prelude::*;
use ratatui::layout::Position;

use crate::{MouseCell, WindowedContext};

/// Renders the [`WindowedContext`] to a texture with `bevy_terminal` and shows it in the primary
/// window. The grid fills the viewport of the camera showing it (the whole window for a camera
/// without one) and `TerminalRenderConfig::raster.scale` follows the window's scale factor and
/// [`UiScale`]; both are overwritten every frame. A texture is shown only while its grid fills
/// that viewport with the cells it was drawn with: never an unfitted frame, such as the 80×24 grid
/// a new context starts with, or a grid fitted to other cells or another viewport.
///
/// Add it, and `Assets<Image>`, before the context is inserted, as
/// [`WindowedPlugins`](crate::WindowedPlugins) with `DefaultPlugins` does: a context that exists
/// first is never shown, and the next `PreUpdate` returns an error saying so. Draw in `Update`,
/// or in `PostUpdate` before [`TerminalSystems::Sync`], which reads the grid; a draw in `Last`
/// shows one frame late.
///
/// The default font is Bevy's built-in monospace font, which has one face: bold and italic look
/// regular until `TerminalRenderConfig` names faces for them (see the repository-only
/// [`windowed_fonts`](https://github.com/ratatui/bevy_ratatui/blob/main/examples/windowed_fonts.rs)
/// example).
///
/// Every `PreUpdate`, and again in `PostUpdate` before Bevy updates cameras, the view is bound with
/// [`UiTargetCamera`] to Bevy UI's default camera if that is an active [`Camera2d`] or [`Camera3d`]
/// on the primary window whose viewport holds a cell inside it, otherwise to the highest-order such
/// camera, otherwise to a [`Camera2d`] the plugin spawns, which it keeps while no camera qualifies
/// (in a window too small for a cell, say). The plugin despawns that camera once the app has one of
/// its own. The view is centred in the viewport.
pub struct WindowedPlugin;

/// [`WindowedPlugin`]'s per-frame `PreUpdate` systems, after Bevy's
/// [`InputSystems`](bevy::input::InputSystems) and before
/// [`UiSystems::Focus`](bevy::ui::UiSystems::Focus). A `PreUpdate` system `.after(WindowedSystems)`
/// sees this frame's input, [`MouseCell`] and resized [`WindowedContext`]; one that changes cameras
/// `.before(WindowedSystems)` is followed in the same frame.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WindowedSystems;

impl Plugin for WindowedPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(RatatuiSourcePlugin::<WindowedContext>::default())
            .init_resource::<MouseCell>()
            .configure_sets(
                PreUpdate,
                WindowedSystems.after(InputSystems).before(UiSystems::Focus),
            )
            .add_observer(unfit)
            .add_systems(PreUpdate, setup.before(WindowedSystems))
            // After every startup schedule, so a camera spawned in any of them is seen. Before any
            // `Update` system draws, so a resize never clears a frame already drawn.
            .add_systems(
                PreUpdate,
                (
                    follow_camera,
                    (follow_window_scale, fit_to_window, track_cursor),
                )
                    .chain()
                    .in_set(WindowedSystems),
            )
            .add_systems(
                PostUpdate,
                (
                    // For a camera changed since `PreUpdate`, before Bevy sets up cameras and UI.
                    follow_camera.before(CameraUpdateSystems),
                    // With the viewport Bevy UI lays out in, before it measures the node.
                    present
                        .after(CameraUpdateSystems)
                        .before(UiSystems::Content),
                )
                    .chain()
                    .after(TerminalSystems::Sync),
            );
    }
}

impl TerminalSource for WindowedContext {
    fn grid(&self) -> &TerminalGrid {
        self.backend().grid()
    }
}

impl RatatuiSource for WindowedContext {
    fn backend_mut(&mut self) -> &mut RatatuiBackend {
        ratatui::Terminal::backend_mut(self)
    }
}

/// The UI node that displays the terminal texture, and whether the context was fitted to its
/// camera since it was inserted: until then the texture holds the 80×24 grid it starts with.
#[derive(Component, Default)]
struct TerminalView {
    fitted: bool,
}

/// Forgets the fit of a context that is replaced or removed.
fn unfit(_: On<Discard<WindowedContext>>, mut views: Query<&mut TerminalView>) {
    for mut view in &mut views {
        view.fitted = false;
    }
}

/// A camera the plugin spawned because the primary window had no usable one.
#[derive(Component)]
struct FallbackCamera;

/// Bevy UI renders only to `Camera2d` and `Camera3d` cameras.
type UiCameraFilter = Or<(With<Camera2d>, With<Camera3d>)>;

/// Spawns the UI node showing the terminal, and reports a context inserted since the last check
/// that can never be shown.
fn setup(
    mut commands: Commands,
    view: Query<(), With<TerminalView>>,
    unshown: Query<Has<TerminalRenderConfig>, (Added<WindowedContext>, Without<TerminalTexture>)>,
) -> Result {
    if view.is_empty() {
        commands.spawn((
            TerminalView::default(),
            ImageNode {
                image_mode: NodeImageMode::Stretch,
                ..default()
            },
            Node {
                justify_self: JustifySelf::Center,
                align_self: AlignSelf::Center,
                ..default()
            },
        ));
    }
    // No match is the valid case: no new context, or one the renderer took up.
    if let Some(configured) = unshown.iter().next() {
        let missing = if configured {
            "Assets<Image>"
        } else {
            "WindowedPlugin"
        };
        return Err(format!(
            "WindowedContext was inserted before {missing} existed, so it is never shown: add \
             WindowedPlugin and Assets<Image> (DefaultPlugins, or AssetPlugin plus \
             init_asset::<Image>()) before inserting the context"
        )
        .into());
    }
    Ok(())
}

/// Binds the view to its camera as [`WindowedPlugin`] documents.
fn follow_camera(
    mut commands: Commands,
    ui_scale: Option<Res<UiScale>>,
    texture: Option<Single<&TerminalTexture, With<WindowedContext>>>,
    ui_camera: DefaultUiCamera,
    cameras: Query<(Entity, &Camera, &RenderTarget, Has<FallbackCamera>), UiCameraFilter>,
    primary_window: Query<&Window, With<PrimaryWindow>>,
    view: Single<(Entity, Option<&UiTargetCamera>), With<TerminalView>>,
) {
    // Without exactly one primary window there is no window to clip viewports to.
    let window = primary_window.single().ok();
    let usable = cameras.iter().filter(|(_, camera, target, _)| {
        on_primary(camera, target, |window| primary_window.contains(window))
            // Holding a cell (a pixel before measuring) in a window with room: not Bevy's sliver.
            && window.is_none_or(|window| {
                let cell = texture.as_deref().and_then(|texture| texture.cell());
                let (scale, cell) = cell.map_or((1.0, Vec2::ONE), |cell| {
                    (raster_per_window(window, ui_scale.as_deref(), cell), cell.physical_size())
                });
                (visible_size(window, Some(camera)).as_vec2() * scale).cmpge(cell).all()
                    || visible_size(window, None).min_element() == 0
            })
    });
    let default = ui_camera.get();
    // The app's own before a fallback, then Bevy UI's default, then the highest order.
    let chosen = usable.max_by_key(|(camera, settings, _, fallback)| {
        (!fallback, Some(*camera) == default, settings.order, *camera)
    });
    // With none usable, an active fallback on the primary window stays: a new one would fare no
    // better, and replacing it every run churns cameras.
    let kept = || {
        cameras.iter().find(|&(_, camera, target, fallback)| {
            fallback && on_primary(camera, target, |window| primary_window.contains(window))
        })
    };
    let chosen = match chosen.or_else(kept) {
        Some((camera, ..)) => camera,
        None => commands.spawn((Camera2d, FallbackCamera)).id(),
    };
    for (camera, .., fallback) in &cameras {
        if fallback && camera != chosen {
            commands.entity(camera).despawn();
        }
    }
    let (view, bound) = view.into_inner();
    if bound.map(|bound| bound.0) != Some(chosen) {
        commands.entity(view).insert(UiTargetCamera(chosen));
    }
}

/// Whether `camera` is active and renders to the primary window, an entity `primary` accepts.
fn on_primary(camera: &Camera, target: &RenderTarget, primary: impl Fn(Entity) -> bool) -> bool {
    camera.is_active
        && match target {
            RenderTarget::Window(WindowRef::Primary) => true,
            RenderTarget::Window(WindowRef::Entity(window)) => primary(*window),
            _ => false,
        }
}

/// Physical pixels per logical UI pixel. A scale that is not a positive number counts as one, as
/// `bevy_terminal` rasterizes it.
fn ui_scale_factor(window: &Window, ui_scale: Option<&UiScale>) -> f32 {
    let scale = window.scale_factor() * ui_scale.map_or(1.0, |scale| scale.0);
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Rasterizes the terminal at the scale the UI displays it, so text stays sharp on HiDPI displays.
fn follow_window_scale(
    window: Single<&Window, With<PrimaryWindow>>,
    ui_scale: Option<Res<UiScale>>,
    config: Single<&mut TerminalRenderConfig, With<WindowedContext>>,
) {
    let scale = ui_scale_factor(&window, ui_scale.as_deref());
    config
        .into_inner()
        .map_unchanged(|c| &mut c.raster.scale)
        .set_if_neq(scale);
}

/// The physical size of the part of `camera`'s viewport (the whole window without one) inside
/// `window`. A camera despawned since `follow_camera` bound it counts as the whole window.
fn visible_size(window: &Window, camera: Option<&Camera>) -> UVec2 {
    let window_size = window.resolution.physical_size();
    camera
        .and_then(|camera| camera.viewport.as_ref())
        .map_or(window_size, |viewport| {
            viewport
                .physical_size
                .min(window_size.saturating_sub(viewport.physical_position))
        })
}

/// Raster pixels of `cell` per physical pixel; whole ones, unlike UI pixels, fit whole cells exactly.
fn raster_per_window(window: &Window, ui_scale: Option<&UiScale>, cell: &CellGeometry) -> f32 {
    cell.raster_scale() / ui_scale_factor(window, ui_scale)
}

/// The grid of the texture's measured cells that fills the visible part of `camera`'s viewport,
/// or `None` before the cells are measured or when no part is visible.
fn fitted_grid(
    window: &Window,
    ui_scale: Option<&UiScale>,
    camera: Option<&Camera>,
    texture: &TerminalTexture,
) -> Option<GridSize> {
    let size = visible_size(window, camera).as_vec2();
    let cell = texture.cell().filter(|_| size.min_element() > 0.0)?;
    Some(cell.grid_for(size * raster_per_window(window, ui_scale, cell)))
}

/// Resizes the grid to fill the camera's viewport. The backend keeps what is drawn until the next
/// draw.
fn fit_to_window(
    window: Single<&Window, With<PrimaryWindow>>,
    ui_scale: Option<Res<UiScale>>,
    fitting: Single<(&TerminalTexture, &mut WindowedContext)>,
    view: Single<(&mut TerminalView, &UiTargetCamera)>,
    cameras: Query<&Camera>,
) {
    let (texture, mut context) = fitting.into_inner();
    let (view, camera) = view.into_inner();
    let camera = cameras.get(camera.0).ok();
    // A minimized window has no size; keep the grid, and what is drawn in it, until it returns.
    let Some(grid) = fitted_grid(&window, ui_scale.as_deref(), camera, texture) else {
        return;
    };
    // Compared first, so that an unchanged context is not marked changed.
    if grid != context.backend().grid().size() {
        context.backend_mut().resize(grid.width, grid.height);
    }
    view.map_unchanged(|view| &mut view.fitted).set_if_neq(true);
}

#[derive(QueryData)]
struct TerminalViewLayout {
    computed: &'static ComputedNode,
    transform: &'static UiGlobalTransform,
    visibility: &'static InheritedVisibility,
    target_camera: &'static ComputedUiTargetCamera,
    image: &'static ImageNode,
    clip: Option<&'static CalculatedClip>,
}

/// Sets [`MouseCell`] to the cell under the cursor in the last UI layout, or `None`.
fn track_cursor(
    window: Option<Single<(Entity, &Window), With<PrimaryWindow>>>,
    texture: Option<Single<&TerminalTexture, With<WindowedContext>>>,
    view: Option<Single<TerminalViewLayout, With<TerminalView>>>,
    cameras: Query<(&Camera, &RenderTarget), UiCameraFilter>,
    mut cursor: ResMut<MouseCell>,
) {
    let cell = || {
        let &(window_entity, window) = window.as_deref()?;
        let texture = texture.as_deref()?;
        let grid = texture.measured()?.grid();
        let view = view.as_deref()?;

        // `content_box()` below asserts on a non-finite size.
        if !view.visibility.get()
            || !view.computed.size().is_finite()
            || view.computed.is_empty()
            || view.image.image != *texture.image()
            || view.image.color.is_fully_transparent()
        {
            return None;
        }

        let (camera, target) = cameras.get(view.target_camera.get()?).ok()?;
        if !on_primary(camera, target, |window| window == window_entity) {
            return None;
        }

        // Not `physical_viewport_rect()`: its `min + size` can overflow `u32`.
        let target_size = camera.physical_target_size()?;
        let viewport_size = camera.physical_viewport_size()?;
        if target_size.min_element() == 0 || viewport_size.min_element() == 0 {
            return None;
        }
        let viewport_origin = camera
            .viewport
            .as_ref()
            .map_or(UVec2::ZERO, |v| v.physical_position);
        let viewport_pos = window.physical_cursor_position()? - viewport_origin.as_vec2();
        if !viewport_pos.cmpge(Vec2::ZERO).all()
            || !viewport_pos.cmplt(viewport_size.as_vec2()).all()
            || view
                .clip
                .is_some_and(|clip| !clip.contains_point(viewport_pos))
        {
            return None;
        }

        // Invert the 2×2 transform and map to the grid with one `f64` division:
        // `UiGlobalTransform::try_inverse` can panic, and `f32` steps drift on cell boundaries.
        let m = view.transform.matrix2;
        let (a, b, c, d) = (
            f64::from(m.x_axis.x),
            f64::from(m.y_axis.x),
            f64::from(m.x_axis.y),
            f64::from(m.y_axis.y),
        );
        let det = a * d - b * c;
        if !det.is_finite() || det == 0.0 {
            return None;
        }
        let delta = viewport_pos.as_dvec2() - view.transform.translation.as_dvec2();
        let adj = DVec2::new(d * delta.x - b * delta.y, a * delta.y - c * delta.x);

        let content = view.computed.content_box();
        let min = content.min.as_dvec2();
        let offset = (adj - min * det) * det.signum();
        let span = (content.max.as_dvec2() - min) * det.abs();
        // Enough: comparisons with NaN are false, and `0 <= offset < span` with a finite `span`
        // rules out an infinite `offset` and a NaN, infinite, zero or negative extent.
        if !span.is_finite() || !offset.cmpge(DVec2::ZERO).all() || !offset.cmplt(span).all() {
            return None;
        }

        // Multiply before dividing so cell boundaries stay exact; clamp rounding at the far edge.
        if grid.width == 0 || grid.height == 0 {
            return None;
        }
        let dimensions = DVec2::new(f64::from(grid.width), f64::from(grid.height));
        let cell = ((offset * dimensions) / span).min(dimensions - DVec2::ONE);
        (cell.cmpge(DVec2::ZERO).all() && cell.cmplt(dimensions).all())
            .then(|| Position::new(cell.x as u16, cell.y as u16))
    };
    cursor.set_if_neq(MouseCell(cell()));
}

/// Shows the rendered texture at its measured size while it fills the view's camera, and nothing
/// once the context is removed.
fn present(
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    ui_scale: Option<Res<UiScale>>,
    cameras: Query<&Camera>,
    texture: Option<Single<&TerminalTexture, With<WindowedContext>>>,
    view: Single<(
        &TerminalView,
        Option<&UiTargetCamera>,
        &mut Node,
        &mut ImageNode,
    )>,
) {
    let (view, camera, mut node, image) = view.into_inner();
    let camera = camera.and_then(|camera| cameras.get(camera.0).ok());
    let fit = |texture: &TerminalTexture| {
        fitted_grid(window.as_deref()?, ui_scale.as_deref(), camera, texture)
    };
    // None if not fitted since the context was inserted, or removed.
    let texture = texture.as_deref().filter(|_| view.fitted);
    let (width, height, shown) = match texture.map(|texture| (texture, texture.measured())) {
        Some((texture, Some(geometry))) if Some(geometry.grid()) == fit(texture) => {
            let size = geometry.logical_size();
            (px(size.x), px(size.y), texture.image().clone())
        }
        // Loading or failed: keep the last frame shown, which was fitted.
        Some((texture, None)) if image.image == *texture.image() => return,
        // Drawn at a grid that does not fit, another context's image, unfitted or removed.
        _ => (Val::Auto, Val::Auto, ImageNode::default().image),
    };
    node.reborrow()
        .map_unchanged(|n| &mut n.width)
        .set_if_neq(width);
    node.map_unchanged(|n| &mut n.height).set_if_neq(height);
    image.map_unchanged(|i| &mut i.image).set_if_neq(shown);
}
