use bevy::{
    camera::RenderTarget,
    ecs::query::QueryData,
    input::{InputSystems, mouse::MouseScrollPixelsPerLine},
    math::DVec2,
    prelude::*,
    ui::{DefaultUiCamera, UiSystems},
    window::{PrimaryWindow, WindowRef},
};
use bevy_terminal_ratatui::prelude::*;
use ratatui::layout::Position;

use crate::RatatuiContext;

/// Renders the [`RatatuiContext`] to a texture with `bevy_terminal` and shows it in the primary
/// window. The grid follows the window's size and `TerminalRenderConfig::raster.scale` its scale
/// factor and [`UiScale`]; both are overwritten every frame.
/// If present, Bevy's app-wide [`MouseScrollPixelsPerLine`] tracks one terminal row in window
/// pixels.
///
/// Add it before the context is inserted, as [`RatatuiPlugins`](crate::RatatuiPlugins) does: a
/// context that exists first is never drawn. Draw in `Update`, or in `PostUpdate` before
/// [`TerminalSystems::Sync`], which reads the grid; a draw in `Last` shows one frame late.
///
/// The default font is Bevy's built-in monospace font, which has one face: bold and italic look
/// regular until `TerminalRenderConfig` names faces for them (see the `windowed_fonts` example).
///
/// On the first `PreUpdate` the view is left to Bevy UI's default camera if that is an active
/// [`Camera2d`] or [`Camera3d`] on the primary window; otherwise it is bound with
/// [`UiTargetCamera`] to another such camera, or to a [`Camera2d`] spawned for it.
pub struct WindowedPlugin;

/// [`WindowedPlugin`]'s per-frame `PreUpdate` systems, after Bevy's
/// [`InputSystems`](bevy::input::InputSystems) and before
/// [`UiSystems::Focus`](bevy::ui::UiSystems::Focus). A `PreUpdate` system `.after(WindowedSystems)`
/// sees this frame's input, [`WindowedCursor`] and resized [`RatatuiContext`].
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WindowedSystems;

/// The terminal cell under the mouse cursor, or `None` when it is over no visible cell. Updated
/// in [`WindowedSystems`] from the last completed UI layout, assuming the view keeps its default
/// image box and orientation; occlusion by other UI nodes is not checked. Windowed mode emits no
/// mouse messages of its own: read this with Bevy's `ButtonInput<MouseButton>` and `MouseWheel`.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowedCursor(pub Option<Position>);

impl Plugin for WindowedPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(RatatuiSourcePlugin::<RatatuiContext>::default())
            .init_resource::<WindowedCursor>()
            .configure_sets(
                PreUpdate,
                WindowedSystems.after(InputSystems).before(UiSystems::Focus),
            )
            // After every startup schedule, so a camera spawned in any of them is seen.
            .add_systems(PreUpdate, setup.run_if(run_once))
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

impl TerminalSource for RatatuiContext {
    fn grid(&self) -> &TerminalGrid {
        self.backend().grid()
    }
}

impl RatatuiSource for RatatuiContext {
    fn backend_mut(&mut self) -> &mut RatatuiBackend {
        ratatui::Terminal::backend_mut(self)
    }
}

/// The UI node that displays the terminal texture.
#[derive(Component)]
struct TerminalView;

/// Bevy UI renders only to `Camera2d` and `Camera3d` cameras.
type UiCameraFilter = Or<(With<Camera2d>, With<Camera3d>)>;

/// Spawns the UI node showing the terminal and picks its camera, as [`WindowedPlugin`] documents.
fn setup(
    mut commands: Commands,
    ui_camera: DefaultUiCamera,
    cameras: Query<(Entity, &Camera, &RenderTarget), UiCameraFilter>,
    primary_window: Query<(), With<PrimaryWindow>>,
) {
    let mut view = commands.spawn((
        TerminalView,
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
    let usable = cameras.iter().filter(|(_, camera, target)| {
        camera.is_active
            && match target {
                RenderTarget::Window(WindowRef::Primary) => true,
                RenderTarget::Window(WindowRef::Entity(window)) => primary_window.contains(*window),
                _ => false,
            }
    });
    let default = ui_camera.get();
    if usable.clone().any(|(camera, ..)| Some(camera) == default) {
        return;
    }
    let camera = match usable.max_by_key(|(camera, settings, _)| (settings.order, *camera)) {
        Some((camera, ..)) => camera,
        None => view.commands().spawn(Camera2d).id(),
    };
    view.insert(UiTargetCamera(camera));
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
    config: Single<&mut TerminalRenderConfig, With<RatatuiContext>>,
) {
    let scale = ui_scale_factor(&window, ui_scale.as_deref());
    config
        .into_inner()
        .map_unchanged(|c| &mut c.raster.scale)
        .set_if_neq(scale);
}

/// Resizes the grid to fill the window. The backend keeps what is drawn until the next draw.
fn fit_to_window(
    window: Single<&Window, With<PrimaryWindow>>,
    ui_scale: Option<Res<UiScale>>,
    texture: Single<&TerminalTexture, With<RatatuiContext>>,
    mut context: ResMut<RatatuiContext>,
    scroll: Option<ResMut<MouseScrollPixelsPerLine>>,
) {
    let window_size = window.resolution.physical_size().as_vec2();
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
    if let Some(mut scroll) = scroll {
        let row_height = cell.physical_size().y / raster_per_window;
        if row_height.is_finite() && row_height > 0.0 && **scroll != row_height {
            **scroll = row_height;
        }
    }
    let grid = cell.grid_for(window_size * raster_per_window);
    // Compared first, so that an unchanged context is not marked changed.
    if grid != context.backend().grid().size() {
        context.backend_mut().resize(grid.width, grid.height);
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

/// Sets [`WindowedCursor`] to the cell under the cursor in the last UI layout, or `None`.
fn track_cursor(
    window: Option<Single<(Entity, &Window), With<PrimaryWindow>>>,
    texture: Option<Single<&TerminalTexture, With<RatatuiContext>>>,
    view: Option<Single<TerminalViewLayout, With<TerminalView>>>,
    cameras: Query<(&Camera, &RenderTarget), UiCameraFilter>,
    mut cursor: ResMut<WindowedCursor>,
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
    cursor.set_if_neq(WindowedCursor(cell()));
}

/// Shows the rendered texture at its measured size, and nothing once the context is removed.
fn present(
    texture: Option<Single<&TerminalTexture, With<RatatuiContext>>>,
    view: Single<(&mut Node, &mut ImageNode), With<TerminalView>>,
) {
    let (width, height, shown) = match &texture {
        Some(texture) => match texture.measured() {
            Some(geometry) => {
                let size = geometry.logical_size();
                (px(size.x), px(size.y), texture.image().clone())
            }
            // Not drawn yet, or failed: keep this context's image, drop a replaced one's.
            None if view.1.image == *texture.image() => return,
            None => (Val::Auto, Val::Auto, ImageNode::default().image),
        },
        None => (Val::Auto, Val::Auto, ImageNode::default().image),
    };
    let (mut node, image) = view.into_inner();
    node.reborrow()
        .map_unchanged(|n| &mut n.width)
        .set_if_neq(width);
    node.map_unchanged(|n| &mut n.height).set_if_neq(height);
    image.map_unchanged(|i| &mut i.image).set_if_neq(shown);
}
