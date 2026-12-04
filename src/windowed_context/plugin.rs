use bevy::{
    camera::RenderTarget,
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
/// [`UiScale`]; both are overwritten every frame. A texture is shown once it was drawn at a
/// fitted grid, never at the grid the context starts with.
///
/// Add it, and `Assets<Image>`, before the context is inserted, as
/// [`WindowedPlugins`](crate::WindowedPlugins) with `DefaultPlugins` does: a context that exists
/// first is never shown, and the first `PreUpdate` returns an error saying so. Draw in `Update`,
/// or in `PostUpdate` before [`TerminalSystems::Sync`], which reads the grid; a draw in `Last`
/// shows one frame late.
///
/// The default font is Bevy's built-in monospace font, which has one face: bold and italic look
/// regular until `TerminalRenderConfig` names faces for them (see the repository-only
/// [`windowed_fonts`](https://github.com/ratatui/bevy_ratatui/blob/main/examples/windowed_fonts.rs)
/// example).
///
/// Every `PreUpdate` the view is bound with [`UiTargetCamera`] to Bevy UI's default camera if that
/// is an active [`Camera2d`] or [`Camera3d`] on the primary window, otherwise to the highest-order
/// such camera, otherwise to a [`Camera2d`] the plugin spawns. The plugin despawns that camera once
/// the app has one of its own.
pub struct WindowedPlugin;

/// [`WindowedPlugin`]'s per-frame `PreUpdate` systems, after Bevy's
/// [`InputSystems`](bevy::input::InputSystems) and before
/// [`UiSystems::Focus`](bevy::ui::UiSystems::Focus). A `PreUpdate` system `.after(WindowedSystems)`
/// sees this frame's input, [`MouseCell`] and resized [`WindowedContext`].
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
            // After every startup schedule, so a camera spawned in any of them is seen, and before
            // the public set, so a camera writer ordered after it is ordered after these.
            .add_systems(
                PreUpdate,
                (setup.run_if(run_once), follow_camera)
                    .chain()
                    .before(WindowedSystems),
            )
            // Before any `Update` system draws, so a resize never clears a frame already drawn.
            .add_systems(
                PreUpdate,
                (follow_window_scale, fit_to_window, track_cursor).in_set(WindowedSystems),
            )
            .add_systems(
                PostUpdate,
                // Before Bevy UI measures and lays out the node.
                present
                    .after(TerminalSystems::Sync)
                    .before(UiSystems::Content),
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

/// The UI node that displays the terminal texture, and the image of the last context fitted to
/// its camera: until then the texture holds the 80×24 grid the context starts with.
#[derive(Component, Default)]
struct TerminalView {
    fitted: Option<AssetId<Image>>,
}

/// A camera the plugin spawned because the primary window had no usable one.
#[derive(Component)]
struct FallbackCamera;

/// Bevy UI renders only to `Camera2d` and `Camera3d` cameras.
type UiCameraFilter = Or<(With<Camera2d>, With<Camera3d>)>;

/// Spawns the UI node showing the terminal, and reports a context that can never be shown.
fn setup(
    mut commands: Commands,
    unshown: Query<Has<TerminalRenderConfig>, (With<WindowedContext>, Without<TerminalTexture>)>,
) -> Result {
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
    // No match is the valid case: no context yet, or one the renderer took up.
    if let Ok(configured) = unshown.single() {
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
    ui_camera: DefaultUiCamera,
    cameras: Query<(Entity, &Camera, &RenderTarget, Has<FallbackCamera>), UiCameraFilter>,
    primary_window: Query<(), With<PrimaryWindow>>,
    view: Single<(Entity, Option<&UiTargetCamera>), With<TerminalView>>,
) {
    let usable = cameras.iter().filter(|(_, camera, target, _)| {
        camera.is_active
            && match target {
                RenderTarget::Window(WindowRef::Primary) => true,
                RenderTarget::Window(WindowRef::Entity(window)) => primary_window.contains(*window),
                _ => false,
            }
    });
    let default = ui_camera.get();
    let own = usable.clone().filter(|(.., fallback)| !fallback);
    let chosen = match own.clone().find(|(camera, ..)| Some(*camera) == default) {
        Some((camera, ..)) => camera,
        None => match own.max_by_key(|(camera, settings, ..)| (settings.order, *camera)) {
            Some((camera, ..)) => camera,
            None => match usable.map(|(camera, ..)| camera).next() {
                Some(fallback) => fallback,
                None => commands.spawn((Camera2d, FallbackCamera)).id(),
            },
        },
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

/// Resizes the grid to fill the camera's viewport. The backend keeps what is drawn until the next
/// draw.
fn fit_to_window(
    window: Single<&Window, With<PrimaryWindow>>,
    ui_scale: Option<Res<UiScale>>,
    texture: Single<&TerminalTexture, With<WindowedContext>>,
    view: Single<(&mut TerminalView, &UiTargetCamera)>,
    cameras: Query<&Camera>,
    mut context: ResMut<WindowedContext>,
) {
    let (mut view, camera) = view.into_inner();
    let window_size = window.resolution.physical_size();
    // Bevy UI lays the view out in the viewport, cut off at the window's edge. A camera despawned
    // since `follow_camera` bound it counts as the whole window until it is replaced next frame.
    let viewport = cameras.get(camera.0).ok().and_then(|c| c.viewport.as_ref());
    let size = viewport.map_or(window_size, |viewport| {
        viewport
            .physical_size
            .min(window_size.saturating_sub(viewport.physical_position))
    });
    let window_size = size.as_vec2();
    // A minimized window has no size; keep the grid, and what is drawn in it, until it returns.
    if window_size.min_element() <= 0.0 {
        return;
    }
    let Some(cell) = texture.cell() else {
        return;
    };
    // Convert to raster pixels, which differ from physical ones when `bevy_terminal` clamped the
    // scale. Whole pixels divide into whole cells exactly; UI pixels at fractional scales do not.
    let raster_per_window = cell.raster_scale() / ui_scale_factor(&window, ui_scale.as_deref());
    let grid = cell.grid_for(window_size * raster_per_window);
    // Compared first, so that an unchanged context is not marked changed.
    if grid != context.backend().grid().size() {
        context.backend_mut().resize(grid.width, grid.height);
    }
    let fitted = Some(texture.image().id());
    if view.fitted != fitted {
        view.fitted = fitted;
    }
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
        let RenderTarget::Window(target) = target else {
            return None;
        };
        if !camera.is_active
            || matches!(target, WindowRef::Entity(entity) if *entity != window_entity)
        {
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
        let max = content.max.as_dvec2();
        let extent = max - min;
        if !extent.is_finite() || !extent.cmpgt(DVec2::ZERO).all() {
            return None;
        }
        let offset = (adj - min * det) * det.signum();
        let span = extent * det.abs();
        if !offset.is_finite()
            || !span.is_finite()
            || !span.cmpgt(DVec2::ZERO).all()
            || !offset.cmpge(DVec2::ZERO).all()
            || !offset.cmplt(span).all()
        {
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

/// Shows the rendered texture at its measured size once fitted, and nothing once the context is
/// removed.
fn present(
    texture: Option<Single<&TerminalTexture, With<WindowedContext>>>,
    view: Single<(&TerminalView, &mut Node, &mut ImageNode)>,
) {
    let (view, mut node, image) = view.into_inner();
    let (width, height, shown) = match &texture {
        Some(texture) => {
            match texture
                .measured()
                .filter(|_| view.fitted == Some(texture.image().id()))
            {
                Some(geometry) => {
                    let size = geometry.logical_size();
                    (px(size.x), px(size.y), texture.image().clone())
                }
                // Not drawn at a fitted grid yet, or failed: keep this context's image, drop a replaced one's.
                None if image.image == *texture.image() => return,
                None => (Val::Auto, Val::Auto, ImageNode::default().image),
            }
        }
        None => (Val::Auto, Val::Auto, ImageNode::default().image),
    };
    node.reborrow()
        .map_unchanged(|n| &mut n.width)
        .set_if_neq(width);
    node.map_unchanged(|n| &mut n.height).set_if_neq(height);
    image.map_unchanged(|i| &mut i.image).set_if_neq(shown);
}
