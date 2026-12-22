//! egui overlay: the details panel, and the overlays on the 3D view
//! (view settings bar, stats, axis gizmo, animation timeline, status
//! messages).

mod gizmo;
mod inspect;
mod list;
pub mod materials;
#[cfg(not(any(windows, target_os = "macos")))]
mod menubar;
pub mod nodes;
mod open_url;
mod panel;
pub mod skeleton;
pub mod style;
pub mod textures;
mod timeline;
mod updates;
mod viewbar;
mod widgets;
pub mod zoom;

use dg_ui::egui_theme_button::ThemeButton;
use egui::{CornerRadius, RichText};

pub use gizmo::GizmoView;
pub use inspect::InspectView;
pub use list::ListPick;
pub use materials::MaterialEntry;
pub use nodes::{NodeTree, TreeKeys};
pub use open_url::UrlPrompt;
pub use textures::{TextureEntry, TextureView};

use crate::camera::Axis;
use crate::renderer::{DebugView, FrameStats, Settings};

/// What the UI shows about the current model.
#[derive(Default)]
pub struct ModelSummary {
    pub file_name: String,
    pub info: mv_core::ModelInfo,
    pub size: glam::Vec3,
    /// What loading warned about and the checks found, errors first.
    pub issues: Vec<mv_core::check::Issue>,
    pub load_ms: f64,
    pub animations: Vec<Clip>,
    /// The materials list (M).
    pub materials: Vec<MaterialEntry>,
    /// The textures list (T).
    pub textures: Vec<TextureEntry>,
    /// The node hierarchy (details panel).
    pub nodes: NodeTree,
    /// GPU memory of all textures, in bytes.
    pub texture_bytes: u64,
    /// The file's cameras, by name.
    pub cameras: Vec<String>,
    /// How many lights the file has.
    pub lights: usize,
    /// Opened from a link (it is not watched for changes).
    pub remote: bool,
}

/// One animation, as the timeline shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub name: String,
    /// Seconds.
    pub duration: f32,
}

impl Clip {
    /// Frames per second for the frame counter and frame stepping. glTF
    /// stores keyframe times in seconds and has no frame rate of its own.
    pub const FPS: f32 = 60.0;

    /// The last frame; frames run from 0 to this.
    pub fn frames(&self) -> u32 {
        (self.duration.max(0.0) * Self::FPS).round() as u32
    }

    /// The frame nearest to `time`.
    pub fn frame_at(&self, time: f32) -> u32 {
        ((time.max(0.0) * Self::FPS).round() as u32).min(self.frames())
    }

    /// The time `delta` frames from the frame nearest to `time`, wrapping
    /// from the last frame to the first and back.
    pub fn step(&self, time: f32, delta: i32) -> f32 {
        let count = i64::from(self.frames()) + 1;
        let frame = (i64::from(self.frame_at(time)) + i64::from(delta)).rem_euclid(count);
        (frame as f32 / Self::FPS).min(self.duration.max(0.0))
    }
}

pub struct UiModel<'a> {
    pub model: Option<&'a ModelSummary>,
    pub settings: &'a mut Settings,
    pub loading: Option<&'a str>,
    /// While the model is downloaded: bytes so far, and the total if known.
    pub download: Option<(u64, Option<u64>)>,
    /// The Open URL dialog.
    pub url_prompt: &'a mut UrlPrompt,
    pub error: Option<&'a str>,
    pub integration: Option<&'a Integration>,
    /// The stats overlay, shown whenever a model is.
    pub stats: Option<&'a StatsView>,
    pub anim: &'a mut crate::viewer::AnimState,
    /// The camera's orientation, for the axis gizmo.
    pub view: GizmoView,
    /// The update line for the status bar (window mode only; the web
    /// version has no bar).
    pub updates: Option<&'a dg_update::updater::Line>,
    /// The theme button: in the status bar, or the web version's menu bar.
    pub themes: &'a mut ThemeButton,
    /// A short message at the bottom of the view ("Copied the view ...").
    pub notice: Option<&'a str>,
    /// Opacity of the white flash over the view after Copy View (0 = none).
    pub flash: f32,
    /// The model has a skeleton (skins, or the nodes of an animation-only
    /// file), for the Bones toggle.
    pub has_skeleton: bool,
    /// Bones is on and cannot be turned off (an animation-only file).
    pub bones_forced: bool,
    /// The rows picked in the materials and textures lists.
    pub material_pick: &'a mut ListPick,
    pub texture_pick: &'a mut ListPick,
    /// The picked texture's view options and images.
    pub texture_view: &'a mut TextureView,
    /// The part clicked in the view (or node picked), described.
    pub inspect: Option<&'a InspectView>,
    /// The selected node (of the part clicked, or picked in the tree).
    pub selected_node: Option<usize>,
    /// The view follows a list's pick, not the node selection (drawn grey).
    pub tree_inactive: bool,
    /// Arrow keys pressed for the node tree.
    pub tree_keys: TreeKeys,
    /// Recently opened files and links, newest first (shown while no
    /// model is open).
    pub recent: &'a [String],
    /// The file camera the view is at (until the user moves it).
    pub active_camera: Option<usize>,
    /// The environment image's name (`None`: the built-in studio), and
    /// whether one is being loaded.
    pub environment: Option<&'a str>,
    pub environment_loading: bool,
    /// The mouse is locked for flying: moving it looks around.
    pub mouse_locked: bool,
}

/// What the stats overlay shows.
pub struct StatsView {
    /// Frames per second and frame time in ms; `None` before it is measured
    /// (and always in screenshot mode).
    pub rate: Option<(f32, f32)>,
    pub frame: FrameStats,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    /// Show this short message at the bottom of the view.
    Notice(String),
    /// Look along an axis, from its positive (`true`) or negative end.
    LookFrom(Axis, bool),
    /// Explorer section buttons (Windows).
    Register,
    Unregister,
    DefaultApps,
    /// Needs administrator rights (registers for all users).
    EnableThumbnails,
    DisableThumbnails,
    /// Finder section button (macOS): make Model Viewer the default app.
    MakeDefault,
    /// A button in the status bar's update line (window mode).
    Update(dg_update::updater::Action),
    /// Open the link typed in the Open URL dialog.
    OpenUrl,
    /// Select a node in the hierarchy (`None`: clear the selection).
    SelectNode(Option<usize>),
    /// Open the recent file or link at this index.
    OpenRecent(usize),
    /// View from the file's camera at this index.
    ViewFromCamera(usize),
    /// Pick an environment image (.hdr) to light the model with.
    LoadEnvironment,
    /// Back to the built-in studio environment.
    StudioEnvironment,
    /// An item of the menu bar drawn in the window (Linux).
    #[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
    Command(crate::command::Command),
    #[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
    ClearRecent,
}

/// The panel's Explorer section (Windows: file association and thumbnail
/// handler) or Finder section (macOS: default app; `registered` and
/// `thumbnails` are unused there).
pub struct Integration {
    pub status: String,
    pub registered: bool,
    /// Explorer thumbnails are registered (for all users).
    pub thumbnails: bool,
    /// Waiting for an administrator step (Windows) or the default-app change
    /// (macOS).
    pub busy: bool,
    /// Another app is the default for one of the model types.
    pub default_elsewhere: bool,
    pub notes: Vec<String>,
    /// Result of the last button press.
    pub message: Option<String>,
}

pub fn draw(ui: &mut egui::Ui, m: UiModel) -> Vec<UiAction> {
    let look = style::look(ui.ctx());
    let mut actions = Vec::new();
    let UiModel {
        model,
        settings,
        loading,
        download,
        url_prompt,
        error,
        integration,
        stats,
        anim,
        view,
        updates,
        themes,
        notice,
        flash,
        has_skeleton,
        bones_forced,
        material_pick,
        texture_pick,
        texture_view,
        inspect,
        selected_node,
        tree_inactive,
        tree_keys,
        recent,
        active_camera,
        environment,
        environment_loading,
        mouse_locked,
    } = m;

    open_url::dialog(ui.ctx(), url_prompt, &mut actions);

    // Windows and macOS have a native menu bar (`menu.rs`).
    #[cfg(not(any(windows, target_os = "macos")))]
    menubar::show(ui, recent, themes, &mut actions);

    // The status bar first, so it runs under the side panel too.
    if let Some(line) = updates {
        updates::status_bar(ui, line, themes, &mut actions);
    }

    egui::Panel::right("details")
        .resizable(true)
        .default_size(300.0)
        .size_range(250.0..=440.0)
        .frame(
            egui::Frame::new()
                .fill(look.panel)
                .inner_margin(egui::Margin::symmetric(10, 10)),
        )
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    panel::show(
                        ui,
                        settings,
                        panel::ViewExtras { active_camera },
                        model,
                        selected_node,
                        tree_inactive,
                        tree_keys,
                        integration,
                        &mut actions,
                    );
                });
        });

    // Overlays on the 3D view.
    let view_rect = ui.available_rect_before_wrap();
    // The view bar at the top left, the stats box under it.
    let mut corner = view_rect.min + egui::vec2(12.0, 12.0);
    let mut below_bar = corner.y;
    if model.is_some() {
        let bones = if !has_skeleton {
            viewbar::Bones::Unavailable
        } else if bones_forced {
            viewbar::Bones::Forced
        } else {
            viewbar::Bones::Available
        };
        let lists = viewbar::Lists {
            meshes: model.is_some_and(|m| m.info.triangles > 0),
            materials: model.is_some_and(|m| !m.materials.is_empty()),
            textures: model.is_some_and(|m| !m.textures.is_empty()),
            file_lights: settings.file_lights && model.is_some_and(|m| m.lights > 0),
        };
        let env = viewbar::Env {
            name: environment,
            loading: environment_loading,
        };
        let bar = viewbar::show(
            ui.ctx(),
            corner,
            view_rect.width() - 24.0,
            env,
            &mut actions,
            settings,
            bones,
            lists,
        );
        corner.y = bar.bottom() + 8.0;
        below_bar = corner.y;
    }
    if let Some(stats) = stats {
        let texture_bytes = model.map_or(0, |m| m.texture_bytes);
        let rect = stats_overlay(ui.ctx(), corner, stats, texture_bytes);
        corner.y = rect.bottom() + 8.0;
    }
    // What was clicked, at the top right below the view bar.
    let mut top_right = view_rect.right_top() + egui::vec2(-12.0, 12.0);
    top_right.y = top_right.y.max(below_bar);
    if let Some(v) = inspect.filter(|_| model.is_some()) {
        inspect::show(ui.ctx(), top_right, v);
    }
    let timeline = model
        .filter(|m| !m.animations.is_empty())
        .and_then(|model| timeline::show(ui.ctx(), view_rect, model, anim));
    // The materials or textures list under the stats box, down to the
    // timeline.
    if let Some(model) = model {
        let height = timeline.map_or(view_rect.bottom() - 12.0, |bar| bar.top() - 8.0) - corner.y;
        match settings.debug {
            DebugView::Materials if !model.materials.is_empty() => {
                materials::show(ui.ctx(), corner, height, &model.materials, material_pick);
            }
            DebugView::Textures if !model.textures.is_empty() => {
                let bottom_left = egui::pos2(corner.x, corner.y + height);
                textures::show(
                    ui.ctx(),
                    corner,
                    bottom_left,
                    &model.textures,
                    texture_pick,
                    texture_view,
                );
            }
            _ => {}
        }
    }
    if model.is_some() {
        // Bottom right; above the timeline when the timeline reaches under it.
        let right = view_rect.right() - 12.0;
        let bottom = match timeline {
            Some(bar) if bar.right() > right - gizmo::SIZE => bar.top() - 8.0,
            _ => view_rect.bottom() - 12.0,
        };
        gizmo::show(
            ui.ctx(),
            egui::pos2(right, bottom - gizmo::SIZE),
            &view,
            &mut actions,
        );
    }

    // Status in the middle of the view: loading, error or empty state.
    let (open_key, url_key) = if cfg!(target_os = "macos") {
        ("Cmd+O", "Cmd+L")
    } else {
        ("Ctrl+O", "Ctrl+L")
    };
    let message = if let Some(name) = loading {
        let text = match download {
            Some((done, total)) => {
                format!("Downloading {name}… {}", download_progress(done, total))
            }
            None => format!("Loading {name}…"),
        };
        Some((text, look.text))
    } else if let Some(err) = error {
        Some((err.to_string(), look.error))
    } else if model.is_none() {
        // A model's textures come with it when its folder is dropped.
        let what = if cfg!(target_arch = "wasm32") {
            "a glTF, FBX, USD, VOX, PLY or splat file (or its folder)"
        } else {
            "a glTF, FBX, USD, VOX, PLY or splat file"
        };
        Some((
            format!("Drop {what} here, press {open_key}, or {url_key} to open a link"),
            look.muted,
        ))
    } else {
        None
    };
    // Copy View: a camera-like flash over the view, fading out quickly.
    if flash > 0.0 {
        let alpha = (flash.min(1.0).powi(2) * 200.0) as u8;
        ui.ctx()
            .layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("copy_flash"),
            ))
            .rect_filled(
                view_rect,
                CornerRadius::ZERO,
                egui::Color32::from_white_alpha(alpha),
            );
    }
    // Bottom centre, above the timeline when there is one: the fly keys
    // while flying, the notice above them.
    let mut bottom = timeline.map_or(view_rect.bottom() - 16.0, |bar| bar.top() - 10.0);
    if settings.fly && model.is_some() {
        let hint = egui::Area::new(egui::Id::unique("fly_hint"))
            .fade_in(false)
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(egui::pos2(view_rect.center().x, bottom))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(look.overlay)
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let lines = [
                            "Flying: W A S D move · Q / E down, up · Shift faster",
                            if mouse_locked {
                                "Mouse: look around · Wheel: speed · Esc: stop"
                            } else if cfg!(target_arch = "wasm32") {
                                // The browser locks the pointer on a click.
                                "Click to look with the mouse, or drag · Wheel: speed · Esc: stop"
                            } else {
                                "Drag to look around · Wheel: speed · Esc: stop"
                            },
                        ];
                        // As wide as the longer line, so centring stays
                        // inside the box.
                        let font = egui::TextStyle::Body.resolve(ui.style());
                        let width = lines
                            .iter()
                            .map(|l| {
                                let g = ui.painter().layout_no_wrap(
                                    l.to_string(),
                                    font.clone(),
                                    look.text,
                                );
                                g.size().x
                            })
                            .fold(0.0, f32::max);
                        ui.set_width(width);
                        ui.vertical_centered(|ui| {
                            for line in lines {
                                ui.add(
                                    egui::Label::new(RichText::new(line).color(look.text)).extend(),
                                );
                            }
                        });
                    });
            });
        bottom = hint.response.rect.top() - 8.0;
    }
    if let Some(text) = notice {
        egui::Area::new(egui::Id::unique("notice"))
            .fade_in(false)
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(egui::pos2(view_rect.center().x, bottom))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(look.overlay)
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(12, 7))
                    .show(ui, |ui| {
                        ui.label(RichText::new(text).color(look.strong));
                    });
            });
    }
    // The recent list, while nothing is open or loading.
    let recent = if model.is_none() && loading.is_none() {
        recent
    } else {
        &[]
    };
    if let Some((text, color)) = message {
        egui::Area::new(egui::Id::unique("status"))
            .fade_in(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .fixed_pos(view_rect.center())
            .interactable(!recent.is_empty())
            .show(ui.ctx(), |ui| {
                ui.set_max_width(view_rect.width() * 0.8);
                // On a box, to be read on any background.
                egui::Frame::new()
                    .fill(look.overlay)
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(20, 14))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            let text = RichText::new(text).size(17.0).color(color);
                            ui.add(egui::Label::new(text).wrap());
                            if !recent.is_empty() {
                                ui.add_space(18.0);
                                recent_list(ui, recent, &mut actions);
                            }
                        });
                    });
            });
    }

    actions
}

/// The recent files and links as buttons: the name, and where it is.
fn recent_list(ui: &mut egui::Ui, recent: &[String], actions: &mut Vec<UiAction>) {
    let look = style::look(ui.ctx());
    ui.label(
        RichText::new("RECENT")
            .size(11.5)
            .strong()
            .color(look.muted),
    );
    ui.add_space(2.0);
    ui.spacing_mut().item_spacing.y = 2.0;
    for (i, entry) in recent.iter().enumerate() {
        let (name, place) = recent_label(entry);
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &name,
            0.0,
            egui::TextFormat::simple(egui::FontId::proportional(14.0), look.text),
        );
        job.append(
            &place,
            10.0,
            egui::TextFormat::simple(egui::FontId::proportional(12.0), look.muted),
        );
        let button = egui::Button::new(job)
            .frame_when_inactive(false)
            .truncate()
            .min_size(egui::vec2(0.0, 24.0));
        if ui.add(button).on_hover_text(entry).clicked() {
            actions.push(UiAction::OpenRecent(i));
        }
    }
}

/// A recent entry as its name and where it is: the file name and its
/// folder, or the link's file name and its site.
pub(crate) fn recent_label(entry: &str) -> (String, String) {
    let path = std::path::Path::new(entry);
    if crate::remote::as_url(path).is_some() {
        let host = entry
            .split_once("://")
            .map_or(entry, |(_, rest)| rest)
            .split('/')
            .next()
            .unwrap_or_default()
            .to_string();
        return (crate::remote::model_name(path), host);
    }
    let name = path
        .file_name()
        .map_or_else(|| entry.to_string(), |n| n.to_string_lossy().into_owned());
    let folder = path
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    (name, folder)
}

fn stats_overlay(
    ctx: &egui::Context,
    corner: egui::Pos2,
    s: &StatsView,
    texture_bytes: u64,
) -> egui::Rect {
    let look = style::look(ctx);
    egui::Area::new(egui::Id::unique("stats_overlay"))
        .fade_in(false)
        .fixed_pos(corner)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(look.overlay)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    // Fixed widths: text that changes size every frame would
                    // make egui re-layout and repaint the overlay forever.
                    let rate = match s.rate {
                        Some((fps, ms)) => format!("{fps:>4.0} fps {ms:>5.1} ms"),
                        None => format!("{:<17}", "-"),
                    };
                    let mut rows = vec![
                        ("FPS", rate),
                        ("Triangles", thousands(s.frame.triangles as usize)),
                        ("Vertices", thousands(s.frame.vertices as usize)),
                        ("Draw calls", s.frame.draw_calls.to_string()),
                    ];
                    if s.frame.splats > 0 {
                        rows.insert(1, ("Splats", thousands(s.frame.splats as usize)));
                    }
                    if texture_bytes > 0 {
                        rows.push(("Textures", textures::megabytes(texture_bytes)));
                    }
                    egui::Grid::new("stats_rows")
                        .num_columns(2)
                        .spacing([12.0, 2.0])
                        .show(ui, |ui| {
                            for (k, v) in rows {
                                ui.label(RichText::new(k).monospace().color(look.muted));
                                ui.label(RichText::new(v).monospace().color(look.strong));
                                ui.end_row();
                            }
                        });
                });
        })
        .response
        .rect
}

/// "45%" when the size is known, else "3.2 MB".
fn download_progress(done: u64, total: Option<u64>) -> String {
    match total.filter(|&t| t > 0) {
        Some(t) => format!("{}%", (done.min(t) * 100 / t)),
        None => format!("{:.1} MB", done as f64 / (1024.0 * 1024.0)),
    }
}

pub(crate) fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn short(v: f32) -> String {
    if v == 0.0 {
        "0".into()
    } else if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else if v.abs() >= 1.0 {
        format!("{v:.2}")
    } else {
        format!("{v:.3}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_download_progress() {
        assert_eq!(download_progress(50, Some(200)), "25%");
        assert_eq!(download_progress(300, Some(200)), "100%");
        assert_eq!(download_progress(3 << 20, None), "3.0 MB");
        assert_eq!(download_progress(0, Some(0)), "0.0 MB");
    }

    #[test]
    fn recent_labels() {
        let (name, place) = recent_label("https://example.com/models/duck.glb");
        assert_eq!((name.as_str(), place.as_str()), ("duck.glb", "example.com"));
        let (name, _) = recent_label("models/helmet.glb");
        assert_eq!(name, "helmet.glb");
    }

    #[test]
    fn formats_thousands() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(1234567), "1,234,567");
    }

    #[test]
    fn clip_frames() {
        let clip = Clip {
            name: String::new(),
            duration: 2.0,
        };
        assert_eq!(clip.frames(), 120);
        assert_eq!(clip.frame_at(0.0), 0);
        assert_eq!(clip.frame_at(1.0), 60);
        assert_eq!(clip.frame_at(5.0), 120);
        // Stepping lands exactly on frames and wraps at both ends.
        assert_eq!(clip.frame_at(clip.step(1.0, 1)), 61);
        assert_eq!(clip.frame_at(clip.step(1.004, -1)), 59);
        assert_eq!(clip.step(0.0, -1), 2.0);
        assert_eq!(clip.step(2.0, 1), 0.0);
        // A duration just short of the last frame still reaches it and
        // wraps from it.
        let short = Clip {
            duration: 1.995,
            ..clip.clone()
        };
        assert_eq!(short.frames(), 120);
        let last = short.step(0.0, -1);
        assert_eq!(short.frame_at(last), 120);
        assert_eq!(short.step(last, 1), 0.0);
        // A clip with no length stays on frame 0.
        let empty = Clip {
            duration: 0.0,
            ..clip
        };
        assert_eq!(empty.step(0.0, 1), 0.0);
    }
}
