//! The viewer state shared by the window and the headless screenshot mode:
//! the loaded model, camera, settings, and one frame of scene + UI rendering.

use crate::camera::OrbitCamera;
use crate::prepare::Prepared;
use crate::readback::Readback;
use web_time::Instant;

use dg_ui::egui_theme::Themes;
use dg_ui::egui_theme_button::ThemeButton;
use mv_core::anim::Pose;

use crate::renderer::{DebugView, FrameStats, GpuScene, Renderer, Settings, SkeletonMode};
use crate::skeleton::Skeleton;
use crate::stats::FrameTimer;
use crate::ui::{
    self, Clip, GizmoView, InspectView, Integration, ListPick, ModelSummary, StatsView, UiAction,
    UiModel,
};

/// How long a notice stays over the view.
const NOTICE_TIME: std::time::Duration = std::time::Duration::from_millis(2500);
/// How long the Copy View flash takes to fade out.
const FLASH_TIME: std::time::Duration = std::time::Duration::from_millis(350);
/// How long Frame, Reset and the gizmo's views take to glide into place.
const CAMERA_MOVE_TIME: std::time::Duration = std::time::Duration::from_millis(300);

/// The camera gliding from one view to another.
#[derive(Debug, Clone, Copy)]
struct CameraMove {
    from: OrbitCamera,
    to: OrbitCamera,
    start: Instant,
}

/// The movement keys held in fly mode (WASD, Q / E, Shift).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FlyKeys {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub down: bool,
    pub up: bool,
    /// Shift: four times as fast.
    pub fast: bool,
}

impl FlyKeys {
    /// The direction held (x right, y up, z forward), not normalised.
    fn direction(&self) -> glam::Vec3 {
        let axis = |neg: bool, pos: bool| pos as i32 as f32 - neg as i32 as f32;
        glam::Vec3::new(
            axis(self.left, self.right),
            axis(self.down, self.up),
            axis(self.back, self.forward),
        )
    }
}

/// Fly speed factors the wheel steps through stay within 1/this..this.
const FLY_SPEED_RANGE: f32 = 64.0;

/// Animation playback.
#[derive(Debug, Clone)]
pub struct AnimState {
    /// The animation shown; `None` shows the rest pose.
    pub current: Option<usize>,
    pub playing: bool,
    /// Seconds into the current animation.
    pub time: f32,
    /// Playback speed factor.
    pub speed: f32,
    /// The pose must be recomputed (time or animation changed).
    pub dirty: bool,
}

impl Default for AnimState {
    fn default() -> Self {
        Self {
            current: None,
            playing: false,
            time: 0.0,
            speed: 1.0,
            dirty: true,
        }
    }
}

/// What is selected in the model: a part clicked in the view (a draw, in
/// the renderer's order) or a node picked in the hierarchy (`draw` none:
/// everything under it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub node: usize,
    pub draw: Option<usize>,
}

/// Which list Up / Down move in: the one last used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArrowFocus {
    /// The materials or textures list over the view.
    #[default]
    List,
    /// The node hierarchy in the details panel.
    Nodes,
}

/// One draw of the model: which instance and mesh primitive it draws, and
/// its material (the renderer's index: one past the scene's materials for
/// the default material).
#[derive(Debug, Clone, Copy)]
struct DrawInfo {
    instance: usize,
    primitive: usize,
    material: usize,
}

pub struct Viewer {
    pub renderer: Renderer,
    /// The loaded model's CPU data (without images), for animation.
    pub model: Option<mv_core::Scene>,
    pub anim: AnimState,
    /// The model's skeleton, if it has skins (or is animation-only), and its
    /// joints' world positions in the current pose (for the overlay).
    skeleton: Option<Skeleton>,
    joint_positions: Vec<glam::Vec3>,
    last_frame: Option<Instant>,
    /// When fly mode last moved the camera (for the frame time).
    last_fly: Option<Instant>,
    pub scene: Option<GpuScene>,
    pub summary: Option<ModelSummary>,
    pub camera: OrbitCamera,
    pub settings: Settings,
    /// The rows picked in the materials and textures lists; what they use
    /// is highlighted while that list is shown.
    pub texture_pick: ListPick,
    /// (materials list)
    /// while the list is on.
    pub material_pick: ListPick,
    /// The picked texture's view: channel, UV layout and their images.
    pub texture_view: ui::TextureView,
    /// The part or node selected by clicking the view or the hierarchy.
    pub selection: Option<Selection>,
    /// Where Up / Down go.
    pub arrow_focus: ArrowFocus,
    /// Arrow keys pressed for the node tree, applied in the next frame.
    tree_keys: ui::TreeKeys,
    /// The model's draws, in the renderer's order.
    draws: Vec<DrawInfo>,
    /// The pose shown (for picking).
    pose: Option<Pose>,
    /// Recently opened files and links, newest first.
    pub recent: Vec<String>,
    /// The file camera the view is at, until the camera is moved.
    pub active_camera: Option<usize>,
    /// The environment image's name (`None`: the built-in studio), and
    /// whether one is being loaded.
    pub environment: Option<String>,
    pub environment_loading: bool,
    /// `false` hides the toolbar and panel entirely (screenshots).
    pub ui_visible: bool,
    /// File name being loaded, if any.
    pub loading: Option<String>,
    /// While a model is downloaded: bytes so far, and the total if known.
    pub download: Option<(u64, Option<u64>)>,
    /// The Open URL dialog.
    pub url_prompt: ui::UrlPrompt,
    pub error: Option<String>,
    /// The panel's Explorer section (window mode on Windows).
    pub integration: Option<Integration>,
    /// The update line for the status bar (window mode only).
    pub updates: Option<dg_update::updater::Line>,
    /// A short message over the view ("Copied the view"), and when it was
    /// set; shown for a few seconds.
    pub notice: Option<(String, Instant)>,
    /// When the view was copied: the view flashes white, fading out.
    pub flash: Option<Instant>,
    camera_move: Option<CameraMove>,
    /// The keys held while flying, set by `Input`.
    pub fly_keys: FlyKeys,
    /// The fly speed factor (the wheel in fly mode).
    pub fly_speed: f32,
    /// The mouse is locked for flying (set by `Input`).
    pub mouse_locked: bool,
    pub egui_ctx: egui::Context,
    /// The theme button and the user's choice of theme.
    pub themes: ThemeButton,
    egui_renderer: egui_wgpu::Renderer,
    /// The 3D viewport (the area not covered by panels), in pixels.
    pub viewport: [f32; 4],
    /// What the previous frame drew, for the stats overlay.
    frame_stats: FrameStats,
    /// Measures the frame rate; off in screenshot mode.
    pub measure_fps: bool,
    timer: FrameTimer,
}

pub struct FrameOutput {
    pub actions: Vec<UiAction>,
    pub platform_output: egui::PlatformOutput,
    /// Whether the title bar should be light or dark, when that changed.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub window_theme: Option<egui::SystemTheme>,
}

impl Viewer {
    /// `themes` is the user's choice of theme, shown from the start.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        themes: Themes,
    ) -> Self {
        let egui_ctx = egui::Context::default();
        // The UI size keys are the app's own (`ui::zoom`), as in the GPUI
        // apps.
        egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        ui::style::apply(&egui_ctx);
        let themes = ThemeButton::with_store(themes, crate::prefs::save_themes, &egui_ctx);
        // The web version's is at the top of the page.
        let themes = if cfg!(target_arch = "wasm32") {
            themes
        } else {
            themes.in_status_bar()
        };
        Self {
            themes,
            renderer: Renderer::new(device, queue, format),
            model: None,
            anim: AnimState::default(),
            skeleton: None,
            joint_positions: Vec::new(),
            last_frame: None,
            last_fly: None,
            scene: None,
            summary: None,
            camera: OrbitCamera::default(),
            settings: Settings::default(),
            material_pick: ListPick::default(),
            texture_pick: ListPick::default(),
            texture_view: ui::TextureView::default(),
            selection: None,
            arrow_focus: ArrowFocus::default(),
            tree_keys: ui::TreeKeys::default(),
            draws: Vec::new(),
            pose: None,
            recent: Vec::new(),
            active_camera: None,
            environment: None,
            environment_loading: false,
            ui_visible: true,
            loading: None,
            download: None,
            url_prompt: ui::UrlPrompt::default(),
            error: None,
            integration: None,
            updates: None,
            notice: None,
            flash: None,
            camera_move: None,
            fly_keys: FlyKeys::default(),
            fly_speed: 1.0,
            mouse_locked: false,
            egui_ctx,
            egui_renderer: egui_wgpu::Renderer::new(
                device,
                format,
                egui_wgpu::RendererOptions {
                    msaa_samples: 1,
                    depth_stencil_format: None,
                    dithering: true,
                    predictable_texture_filtering: false,
                },
            ),
            viewport: [0.0, 0.0, 1.0, 1.0],
            frame_stats: FrameStats::default(),
            measure_fps: false,
            timer: FrameTimer::default(),
        }
    }

    pub fn aspect(&self) -> f32 {
        self.viewport[2].max(1.0) / self.viewport[3].max(1.0)
    }

    /// Shows a freshly loaded model in the home view; or, with `keep`, a
    /// new version of the same model (reloaded) where the old one was: the
    /// camera, the list picks, the selection and the animation stay where
    /// they still fit.
    pub fn set_model(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        prepared: Prepared,
        keep: bool,
    ) {
        let scene = self.renderer.upload(device, queue, &prepared);
        if keep {
            self.camera.scene_radius = scene.bounds.radius().max(1e-4);
            self.camera.scene_center = scene.bounds.center();
        } else {
            self.camera = OrbitCamera::home(&scene.bounds, self.aspect());
            self.camera_move = None;
            self.active_camera = None;
        }
        let materials = ui::materials::entries(&prepared.scene, &|t| {
            let image = prepared.scene.textures.get(t)?.image?;
            average_color(prepared.mips.get(image)?.as_ref()?)
        });
        let material_draws: Vec<usize> = materials.iter().map(|m| m.draws).collect();
        let textures = ui::textures::entries(
            &self.egui_ctx,
            &prepared.scene,
            &prepared.mips,
            &material_draws,
        );
        self.summary = Some(ModelSummary {
            file_name: crate::remote::model_name(&prepared.path),
            info: prepared.scene.info.clone(),
            size: prepared.scene.bounds.size(),
            issues: issues(&prepared, scene.upload_note.as_deref()),
            load_ms: prepared.load_ms,
            animations: prepared
                .scene
                .animations
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    let name = a.name.clone().filter(|n| !n.is_empty());
                    Clip {
                        name: name.unwrap_or_else(|| format!("Animation {}", i + 1)),
                        duration: a.duration,
                    }
                })
                .collect(),
            materials,
            textures,
            nodes: ui::NodeTree::new(&prepared.scene),
            remote: crate::remote::as_url(&prepared.path).is_some(),
            cameras: prepared
                .scene
                .cameras
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    c.name
                        .clone()
                        .filter(|n| !n.trim().is_empty())
                        .unwrap_or_else(|| format!("Camera {}", i + 1))
                })
                .collect(),
            lights: prepared.scene.lights.len(),
            texture_bytes: prepared
                .mips
                .iter()
                .flatten()
                .flat_map(|c| &c.levels)
                .map(|l| l.len() as u64)
                .sum(),
        });
        // Made again for the new model when needed.
        self.texture_view.picture_for = None;
        self.texture_view.uv_for = None;
        let draws = draw_infos(&prepared.scene);
        let animations = prepared.scene.animations.len();
        let summary = self.summary.as_ref();
        let lists = summary.map_or((0, 0), |s| (s.materials.len(), s.textures.len()));
        if keep {
            let fits = |pick: &mut ListPick, len: usize| {
                pick.selected = pick.selected.filter(|&i| i < len);
            };
            fits(&mut self.material_pick, lists.0);
            fits(&mut self.texture_pick, lists.1);
            let nodes = prepared.scene.nodes.len();
            self.selection = self
                .selection
                .filter(|s| s.node < nodes && s.draw.is_none_or(|d| d < draws.len()));
            if self.anim.current.is_some_and(|a| a < animations) {
                self.anim.dirty = true;
            } else {
                self.anim = AnimState {
                    current: (animations > 0).then_some(0),
                    playing: animations > 0,
                    ..AnimState::default()
                };
            }
        } else {
            self.material_pick = ListPick::default();
            self.texture_pick = ListPick::default();
            self.selection = None;
            // Play the first animation, if any, like most viewers do.
            self.anim = AnimState {
                current: (animations > 0).then_some(0),
                playing: animations > 0,
                ..AnimState::default()
            };
        }
        self.draws = draws;
        self.pose = None;
        self.scene = Some(scene);
        let mut model = prepared.scene;
        model.images = Vec::new();
        // The GPU copy (and its sorter) has all the splats need.
        model.splats = None;
        self.skeleton = Skeleton::new(&model);
        self.joint_positions.clear();
        self.model = Some(model);
        self.loading = None;
        self.download = None;
        self.error = None;
    }

    /// The model has animations but no mesh: the skeleton is all there is
    /// to see, so it is always shown.
    pub fn bones_forced(&self) -> bool {
        self.model
            .as_ref()
            .is_some_and(mv_core::Scene::is_animation_only)
    }

    /// What stands out in the 3D view, one flag per draw: the parts using
    /// the material picked in the materials list, or the texture picked in
    /// the textures list, while that list was used last; otherwise the
    /// selected part or node.
    fn highlight(&self) -> Option<Vec<u32>> {
        let model = self.model.as_ref()?;
        let flag = |hit: &dyn Fn(&DrawInfo) -> bool| -> Vec<u32> {
            self.draws.iter().map(|d| hit(d) as u32).collect()
        };
        let list = self.list_drives();
        match self.settings.debug {
            DebugView::Materials if list => {
                let m = self.material_pick.selected?;
                return Some(flag(&|d| d.material == m));
            }
            DebugView::Textures if list => {
                let picked = self.texture_pick.selected?;
                let materials = &self.summary.as_ref()?.textures.get(picked)?.materials;
                return Some(flag(&|d| materials.contains(&d.material)));
            }
            _ => {}
        }
        let sel = self.selection?;
        Some(match sel.draw {
            Some(i) => (0..self.draws.len()).map(|d| (d == i) as u32).collect(),
            None => {
                let under = subtree(model, sel.node);
                flag(&|d| {
                    model
                        .instances
                        .get(d.instance)
                        .is_some_and(|inst| under[inst.node])
                })
            }
        })
    }

    /// The view highlights the pick of the materials or textures list (it
    /// was used last and has a pick), not the node selection.
    fn list_drives(&self) -> bool {
        self.arrow_focus == ArrowFocus::List
            && match self.settings.debug {
                DebugView::Materials => self.material_pick.selected.is_some(),
                DebugView::Textures => self.texture_pick.selected.is_some(),
                _ => false,
            }
    }

    /// Selects what is under `ndc` (-1..1 in the 3D view, y up): the part
    /// clicked, and its material or texture in the list shown. Clicking
    /// empty space clears the selection.
    pub fn click(&mut self, ndc: glam::Vec2) {
        let (Some(model), Some(pose)) = (&self.model, &self.pose) else {
            return;
        };
        let view_proj = self.camera.proj(self.aspect()) * self.camera.view();
        let (origin, dir) = crate::pick::ray(view_proj, ndc);
        // The arrow keys follow the click: to the list it picks in, if
        // shown, else to the node tree.
        self.arrow_focus = match self.settings.debug {
            DebugView::Materials | DebugView::Textures => ArrowFocus::List,
            _ => ArrowFocus::Nodes,
        };
        let Some(hit) = crate::pick::pick(model, pose, origin, dir) else {
            self.selection = None;
            match self.settings.debug {
                DebugView::Materials => self.material_pick.selected = None,
                DebugView::Textures => self.texture_pick.selected = None,
                _ => {}
            }
            return;
        };
        let node = model.instances[hit.instance].node;
        self.selection = Some(Selection {
            node,
            draw: Some(hit.draw),
        });
        let Some(info) = self.draws.get(hit.draw).copied() else {
            return;
        };
        match self.settings.debug {
            DebugView::Materials => {
                self.material_pick.selected = Some(info.material);
                self.material_pick.scroll = true;
            }
            DebugView::Textures => {
                let Some(summary) = &self.summary else { return };
                let uses = |t: usize| {
                    summary
                        .textures
                        .get(t)
                        .is_some_and(|e| e.materials.contains(&info.material))
                };
                // Keep the picked texture if this part uses it.
                if !self.texture_pick.selected.is_some_and(uses) {
                    self.texture_pick.selected = (0..summary.textures.len()).find(|&t| uses(t));
                    self.texture_pick.scroll = true;
                }
            }
            _ => {}
        }
    }

    /// Clears the selection (Esc); whether there was one.
    pub fn clear_selection(&mut self) -> bool {
        self.selection.take().is_some()
    }

    /// The card describing the selection.
    fn inspect(&self) -> Option<InspectView> {
        let sel = self.selection?;
        let model = self.model.as_ref()?;
        let summary = self.summary.as_ref()?;
        let node_name = |n: usize| {
            model
                .nodes
                .get(n)
                .and_then(|n| n.name.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("Node {n}"))
        };
        let mut rows = Vec::new();
        if let Some(d) = sel.draw {
            let info = self.draws.get(d)?;
            let inst = model.instances.get(info.instance)?;
            let mesh = model.meshes.get(inst.mesh)?;
            let p = mesh.primitives.get(info.primitive)?;
            let mesh_name = mesh
                .name
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("Mesh {}", inst.mesh));
            let mesh_text = if mesh.primitives.len() > 1 {
                format!(
                    "{mesh_name} (part {} of {})",
                    info.primitive + 1,
                    mesh.primitives.len()
                )
            } else {
                mesh_name
            };
            rows.push(("Mesh", mesh_text));
            let material = summary
                .materials
                .get(info.material)
                .map_or_else(|| "(none)".to_string(), |m| m.name.clone());
            rows.push(("Material", material));
            rows.push(("Triangles", ui::thousands(p.triangle_count())));
            rows.push(("Vertices", ui::thousands(p.positions.len())));
            rows.push(("Draw call", format!("{} of {}", d + 1, self.draws.len())));
            if inst.skin.is_some() {
                rows.push(("Skinned", "yes".to_string()));
            }
            return Some(InspectView {
                kind: "Part",
                title: node_name(sel.node),
                rows,
            });
        }
        let under = subtree(model, sel.node);
        let mut parts = 0;
        let mut triangles = 0;
        for d in &self.draws {
            let Some(inst) = model.instances.get(d.instance) else {
                continue;
            };
            if under[inst.node] {
                parts += 1;
                triangles += model.meshes[inst.mesh].primitives[d.primitive].triangle_count();
            }
        }
        let node = model.nodes.get(sel.node)?;
        rows.push(("Children", node.children.len().to_string()));
        rows.push(("Parts", ui::thousands(parts)));
        rows.push(("Triangles", ui::thousands(triangles)));
        if let Some(parent) = node.parent {
            rows.push(("Parent", node_name(parent)));
        }
        Some(InspectView {
            kind: "Node",
            title: node_name(sel.node),
            rows,
        })
    }

    /// Makes the images the picked texture's view needs: the channel shown
    /// and the UV layout, when they are not made yet.
    fn prepare_texture_view(&mut self) {
        if self.settings.debug != DebugView::Textures {
            return;
        }
        let (Some(i), Some(summary), Some(model)) =
            (self.texture_pick.selected, &self.summary, &self.model)
        else {
            return;
        };
        let Some(entry) = summary.textures.get(i) else {
            return;
        };
        let tv = &mut self.texture_view;
        let channel = tv.channel;
        if channel != ui::textures::Channel::Rgba && tv.picture_for != Some((i, channel)) {
            tv.picture = entry.pixels.as_ref().and_then(|p| {
                let rgba = channel.apply(&p.rgba)?;
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [p.width as usize, p.height as usize],
                    &rgba,
                );
                Some(self.egui_ctx.load_texture(
                    "texture channel",
                    image,
                    egui::TextureOptions::LINEAR,
                ))
            });
            tv.picture_for = Some((i, channel));
        }
        if tv.uv && tv.uv_for != Some(i) {
            // Sharp lines: at least 512 texels on the long side.
            let (w, h) = entry.size.unwrap_or((512, 512));
            let scale = 512.0 / w.max(h).max(1) as f32;
            let (w, h) = (
                ((w as f32 * scale).round() as u32).max(1),
                ((h as f32 * scale).round() as u32).max(1),
            );
            let rgba = ui::textures::uv_layout(model, i, w, h);
            let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
            tv.uv_image = Some(self.egui_ctx.load_texture(
                "texture uv layout",
                image,
                egui::TextureOptions::LINEAR,
            ));
            tv.uv_for = Some(i);
        }
    }

    /// Moves the shown list's selection `delta` rows (Up / Down).
    /// Up / Down go to the list last used: the materials or textures list
    /// (while shown) or the node tree.
    pub fn step_list(&mut self, delta: i32) {
        let Some(summary) = &self.summary else { return };
        if self.arrow_focus == ArrowFocus::List {
            match self.settings.debug {
                DebugView::Materials if !summary.materials.is_empty() => {
                    return self.material_pick.step(summary.materials.len(), delta);
                }
                DebugView::Textures if !summary.textures.is_empty() => {
                    return self.texture_pick.step(summary.textures.len(), delta);
                }
                _ => {}
            }
        }
        self.tree_keys.step += delta;
    }

    /// Left / Right: fold or open the selected node while the tree has the
    /// arrow keys and a node is selected; otherwise step a paused animation.
    /// Runs a command that changes only the view (the window runs the
    /// others: opening, saving, the clipboard, updates).
    pub fn run_command(&mut self, command: crate::command::Command) {
        use crate::command::Command;
        let v = self;
        match command {
            Command::Reset => v.reset_view(),
            Command::Shading(mode) => v.settings.shading = mode,
            Command::Lighting => v.settings.lighting ^= true,
            Command::Shadows => v.settings.shadows ^= true,
            Command::Wireframe => v.settings.wireframe ^= true,
            Command::Grid => v.settings.grid ^= true,
            Command::Materials => v.toggle_debug(DebugView::Materials),
            Command::Textures => v.toggle_debug(DebugView::Textures),
            Command::PrevMaterial => v.step_list(-1),
            Command::NextMaterial => v.step_list(1),
            Command::DrawCalls => v.toggle_debug(DebugView::DrawCalls),
            // Off, bones, bones and names; never off for an animation-only
            // file.
            Command::Skeleton => {
                let forced = v.bones_forced();
                v.settings.skeleton = v.settings.skeleton.shown(forced).next(!forced);
            }
            Command::NextCamera => v.next_camera(),
            Command::Fly => v.set_fly(!v.settings.fly),
            Command::Vsync => v.settings.vsync ^= true,
            Command::PrevFrame => v.left_right(-1),
            Command::NextFrame => v.left_right(1),
            _ => {}
        }
    }

    /// The theme on screen is a dark one, for the native menu bar.
    #[cfg(any(windows, target_os = "macos"))]
    pub fn dark(&self) -> bool {
        dg_ui::egui_theme::current(&self.egui_ctx).dark
    }

    /// The UI has the keyboard: a text field, or the list of themes, which
    /// takes the arrow keys, Enter and Esc.
    pub fn wants_keys(&self) -> bool {
        self.themes.is_open() || self.egui_ctx.egui_wants_keyboard_input()
    }

    pub fn left_right(&mut self, delta: i32) {
        if self.arrow_focus == ArrowFocus::Nodes && self.selection.is_some() {
            self.tree_keys.fold += delta;
        } else {
            self.step_frame(delta);
        }
    }

    /// Turns a debug view on or off (M, T, D); a list turned on gets the
    /// arrow keys.
    pub fn toggle_debug(&mut self, view: DebugView) {
        self.settings.debug = self.settings.debug.toggle(view);
        if matches!(
            self.settings.debug,
            DebugView::Materials | DebugView::Textures
        ) {
            self.arrow_focus = ArrowFocus::List;
        }
    }

    /// Moves playback forward by the time since the last frame and uploads
    /// the pose when it changed.
    fn advance_animation(&mut self, queue: &wgpu::Queue) {
        let now = Instant::now();
        let dt = self
            .last_frame
            .map_or(0.0, |t| (now - t).as_secs_f32().min(0.1));
        self.last_frame = Some(now);
        let (Some(model), Some(gpu)) = (&self.model, &mut self.scene) else {
            return;
        };
        let a = &mut self.anim;
        let duration = a
            .current
            .and_then(|i| model.animations.get(i))
            .map_or(0.0, |x| x.duration);
        if a.playing && a.current.is_some() {
            a.time += dt * a.speed;
            if duration > 0.0 {
                a.time = a.time.rem_euclid(duration);
            }
            a.dirty = true;
        }
        if a.dirty {
            a.dirty = false;
            let pose = match a.current {
                Some(i) => Pose::at(model, i, a.time),
                None => Pose::rest(model),
            };
            gpu.update(queue, model, &pose);
            if let Some(s) = &self.skeleton {
                self.joint_positions = s.positions(&pose);
            }
            self.pose = Some(pose);
        }
    }

    /// Moves a paused animation `delta` frames (wrapping at the ends).
    pub fn step_frame(&mut self, delta: i32) {
        let a = &mut self.anim;
        let Some(clip) = a
            .current
            .and_then(|i| self.summary.as_ref()?.animations.get(i))
        else {
            return;
        };
        if !a.playing {
            a.time = clip.step(a.time, delta);
            a.dirty = true;
        }
    }

    /// Renders the 3D view alone (no overlays) at its size in pixels and
    /// returns it as RGBA8: what Copy View puts on the clipboard and Save
    /// View writes. With `transparent`, the background (and grid) is left
    /// out (see [`Capture`]).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn capture_view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        transparent: bool,
    ) -> Result<(u32, u32, Vec<u8>), String> {
        let capture = self.start_capture(device, queue, transparent);
        let frames = capture
            .frames
            .into_iter()
            .map(|f| f.wait(device))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Capture::finish(capture.size, frames))
    }

    /// Draws the 3D view for [`capture_view`](Self::capture_view) and
    /// starts reading it back; the browser awaits [`Capture::read`].
    pub fn start_capture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        transparent: bool,
    ) -> Capture {
        let settings = self.settings;
        let [_, _, w, h] = self.viewport;
        let size = (w.round().max(1.0) as u32, h.round().max(1.0) as u32);
        let frames = if transparent {
            let on = |background| Settings {
                background,
                grid: false,
                environment_background: false,
                ..settings
            };
            vec![
                self.render_view(device, queue, size, &on([0.0; 3])),
                self.render_view(device, queue, size, &on([1.0; 3])),
            ]
        } else {
            vec![self.render_view(device, queue, size, &settings)]
        };
        Capture { size, frames }
    }

    /// Sorts the model's splats, if any, for the current view: with `wait`
    /// before drawing, else on a worker thread (the order arrives in a
    /// later frame).
    fn update_splats(&mut self, queue: &wgpu::Queue, wait: bool) {
        let view = self.camera.view();
        if let Some(splats) = self.scene.as_mut().and_then(|s| s.splats.as_mut()) {
            splats.update(queue, &view, wait);
        }
    }

    /// Draws one frame of the 3D view with `settings` and starts reading it
    /// back (RGBA8, alpha as drawn).
    fn render_view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: (u32, u32),
        settings: &Settings,
    ) -> Readback {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("copy view"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.renderer.format(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        let viewport = [0.0, 0.0, size.0 as f32, size.1 as f32];
        let highlight = self.highlight();
        self.update_splats(queue, true);
        self.renderer.render(
            device,
            queue,
            &mut encoder,
            &view,
            size,
            viewport,
            self.scene.as_ref(),
            &self.camera,
            settings,
            highlight.as_deref(),
        );
        queue.submit(Some(encoder.finish()));
        Readback::start(device, queue, &texture, size)
    }

    /// Glides to the view of the file's camera `i`, as posed now.
    pub fn view_from_camera(&mut self, i: usize) {
        let (Some(model), Some(scene)) = (&self.model, &self.scene) else {
            return;
        };
        let Some(camera) = model.cameras.get(i) else {
            return;
        };
        let rest;
        let pose = match &self.pose {
            Some(p) => p,
            None => {
                rest = Pose::rest(model);
                &rest
            }
        };
        let world = pose.world.get(camera.node).copied().unwrap_or_default();
        let eye = world.transform_point3(glam::Vec3::ZERO);
        let fov_y = match camera.projection {
            mv_core::Projection::Perspective { yfov, .. } => yfov,
            // Orthographic: the angle that shows the same height at the
            // model's distance.
            mv_core::Projection::Orthographic { ymag, .. } => {
                let d = eye.distance(scene.bounds.center()).max(1e-4);
                2.0 * (ymag / d).atan()
            }
        };
        let to = OrbitCamera::from_camera(world, fov_y, &scene.bounds);
        self.move_camera(to);
        self.active_camera = Some(i);
    }

    /// Views from the file's next camera (C).
    pub fn next_camera(&mut self) {
        let count = self.model.as_ref().map_or(0, |m| m.cameras.len());
        if count > 0 {
            let next = self.active_camera.map_or(0, |i| (i + 1) % count);
            self.view_from_camera(next);
        }
    }

    /// Back to the home view (R, Home), gliding there.
    pub fn reset_view(&mut self) {
        if let Some(scene) = &self.scene {
            let to = OrbitCamera::home(&scene.bounds, self.aspect());
            self.move_camera(to);
            self.active_camera = None;
        }
    }

    /// Turns fly mode on or off. Keys held are let go either way.
    pub fn set_fly(&mut self, on: bool) {
        self.settings.fly = on;
        self.fly_keys = FlyKeys::default();
    }

    /// Changes the fly speed by `steps` wheel notches, and says so.
    pub fn step_fly_speed(&mut self, steps: f32) {
        self.fly_speed =
            (self.fly_speed * 1.25f32.powf(steps)).clamp(1.0 / FLY_SPEED_RANGE, FLY_SPEED_RANGE);
        let text = if self.fly_speed >= 1.0 {
            format!("Fly speed: {:.1}×", self.fly_speed)
        } else {
            format!("Fly speed: 1/{:.1}", 1.0 / self.fly_speed)
        };
        self.notice = Some((text.replace(".0", ""), Instant::now()));
    }

    /// Moves the camera by the fly keys held, over `dt` seconds.
    fn advance_fly(&mut self, dt: f32) {
        if !self.settings.fly || self.scene.is_none() {
            return;
        }
        let dir = self.fly_keys.direction();
        if dir == glam::Vec3::ZERO {
            return;
        }
        let boost = if self.fly_keys.fast { 4.0 } else { 1.0 };
        let speed = self.camera.fly_speed() * self.fly_speed * boost;
        self.camera_mut().fly(dir.normalize() * speed * dt);
    }

    /// Starts gliding from the current view to `to`.
    fn move_camera(&mut self, to: OrbitCamera) {
        self.camera_move = Some(CameraMove {
            from: self.camera,
            to,
            start: Instant::now(),
        });
    }

    /// The camera, for direct manipulation (orbit, pan, zoom): stops any
    /// glide, so the user's input wins.
    pub fn camera_mut(&mut self) -> &mut OrbitCamera {
        self.camera_move = None;
        self.active_camera = None;
        &mut self.camera
    }

    /// Moves a glide on to `now`, with an ease-out.
    fn advance_camera(&mut self, now: Instant) {
        let Some(m) = self.camera_move else {
            return;
        };
        let t = now.duration_since(m.start).as_secs_f32() / CAMERA_MOVE_TIME.as_secs_f32();
        if t >= 1.0 {
            self.camera = m.to;
            self.camera_move = None;
        } else {
            let eased = 1.0 - (1.0 - t).powi(3);
            self.camera = m.from.lerp(&m.to, eased);
        }
    }

    /// Runs the UI and renders one frame into `target`.
    pub fn frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        size: (u32, u32),
        raw_input: egui::RawInput,
    ) -> FrameOutput {
        let mut actions = Vec::new();
        let mut central = egui::Rect::NOTHING;
        let ctx = self.egui_ctx.clone();
        let ui_visible = self.ui_visible;
        let now = Instant::now();
        let dt = self
            .last_fly
            .map_or(0.0, |t| (now - t).as_secs_f32().min(0.1));
        self.last_fly = Some(now);
        self.advance_fly(dt);
        self.advance_camera(now);
        if self
            .notice
            .as_ref()
            .is_some_and(|(_, at)| now.duration_since(*at) > NOTICE_TIME)
        {
            self.notice = None;
        }
        let notice = self.notice.as_ref().map(|(text, _)| text.clone());
        let flash = self.flash.map_or(0.0, |at| {
            1.0 - now.duration_since(at).as_secs_f32() / FLASH_TIME.as_secs_f32()
        });
        if flash <= 0.0 {
            self.flash = None;
        }
        let stats = self.scene.is_some().then(|| StatsView {
            rate: if self.measure_fps {
                self.timer.rate(now)
            } else {
                None
            },
            frame: self.frame_stats,
        });
        self.prepare_texture_view();
        let inspect = self.inspect();
        let picks_before = (
            self.material_pick.selected,
            self.texture_pick.selected,
            self.settings.debug,
        );
        let tree_keys = std::mem::take(&mut self.tree_keys);
        // The selection the view does not follow is drawn grey.
        let list_inactive = self.arrow_focus != ArrowFocus::List;
        self.material_pick.inactive = list_inactive;
        self.texture_pick.inactive = list_inactive;
        let tree_inactive = self.list_drives();
        let (right, up) = self.camera.basis();
        let view = GizmoView {
            right,
            up,
            back: self.camera.back_dir(),
        };
        // The skeleton overlay, drawn in both modes (also --no-ui shots).
        let bones_forced = self.bones_forced();
        let skeleton = self.skeleton.as_ref().filter(|_| self.scene.is_some());
        let mode = self.settings.skeleton.shown(bones_forced);
        let positions = &self.joint_positions;
        let camera = self.camera;
        let draw_skeleton = |ui: &egui::Ui, rect: egui::Rect| {
            if let Some(s) = skeleton.filter(|_| mode != SkeletonMode::Off) {
                let aspect = rect.width().max(1.0) / rect.height().max(1.0);
                let view_proj = camera.proj(aspect) * camera.view();
                let names = mode == SkeletonMode::Names;
                ui::skeleton::show(ui.ctx(), rect, view_proj, positions, s, names);
            }
        };
        let mut full = ctx.run_ui(raw_input, |ui| {
            #[cfg(not(target_arch = "wasm32"))]
            ui::zoom::keys(ui.ctx());
            if !ui_visible {
                central = ui.available_rect_before_wrap();
                draw_skeleton(ui, central);
                return;
            }
            actions = ui::draw(
                ui,
                UiModel {
                    model: self.summary.as_ref(),
                    settings: &mut self.settings,
                    loading: self.loading.as_deref(),
                    download: self.download,
                    url_prompt: &mut self.url_prompt,
                    error: self.error.as_deref(),
                    integration: self.integration.as_ref(),
                    stats: stats.as_ref(),
                    anim: &mut self.anim,
                    view,
                    updates: self.updates.as_ref(),
                    themes: &mut self.themes,
                    notice: notice.as_deref(),
                    flash: flash.max(0.0),
                    has_skeleton: skeleton.is_some(),
                    bones_forced,
                    material_pick: &mut self.material_pick,
                    texture_pick: &mut self.texture_pick,
                    texture_view: &mut self.texture_view,
                    inspect: inspect.as_ref(),
                    selected_node: self.selection.map(|s| s.node),
                    tree_inactive,
                    tree_keys,
                    recent: &self.recent,
                    active_camera: self.active_camera,
                    environment: self.environment.as_deref(),
                    environment_loading: self.environment_loading,
                    mouse_locked: self.mouse_locked,
                },
            );
            central = ui.available_rect_before_wrap();
            draw_skeleton(ui, central);
        });
        let ppp = full.pixels_per_point;
        let old_aspect = self.aspect();
        self.viewport = [
            central.min.x * ppp,
            central.min.y * ppp,
            central.width() * ppp,
            central.height() * ppp,
        ];
        // Keep the model filling the view when the panel opens or the
        // window resizes; a flying eye stays where it is.
        if (self.aspect() - old_aspect).abs() > 1e-3 && self.scene.is_some() && !self.settings.fly {
            let s = (old_aspect.min(1.0) / self.aspect().min(1.0)).max(1e-3);
            self.camera.distance *= s;
            if let Some(m) = &mut self.camera_move {
                m.from.distance *= s;
                m.to.distance *= s;
            }
        }

        // A row clicked in the materials or textures list, or a list turned
        // on from the view bar, takes the arrow keys back from the node tree.
        let picks_after = (
            self.material_pick.selected,
            self.texture_pick.selected,
            self.settings.debug,
        );
        if picks_after != picks_before {
            self.arrow_focus = ArrowFocus::List;
        }

        // The other actions are handled by the window.
        for action in &actions {
            match action {
                &UiAction::ViewFromCamera(i) => self.view_from_camera(i),
                &UiAction::LookFrom(axis, positive) => {
                    self.active_camera = None;
                    let mut to = self.camera_move.map_or(self.camera, |m| m.to);
                    to.look_from(axis, positive);
                    self.move_camera(to);
                }
                UiAction::Notice(text) => self.notice = Some((text.clone(), Instant::now())),
                &UiAction::SelectNode(node) => {
                    self.selection = node.map(|node| Selection { node, draw: None });
                    self.arrow_focus = ArrowFocus::Nodes;
                }
                _ => {}
            }
        }

        let paint_jobs = ctx.tessellate(full.shapes, ppp);
        for (id, deltas) in &full.textures_delta.set {
            for delta in deltas {
                self.egui_renderer.update_texture(device, queue, *id, delta);
            }
        }
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [size.0, size.1],
            pixels_per_point: ppp,
        };

        self.advance_animation(queue);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("frame"),
        });
        let highlight = self.highlight();
        self.update_splats(queue, false);
        self.frame_stats = self.renderer.render(
            device,
            queue,
            &mut encoder,
            target,
            size,
            self.viewport,
            self.scene.as_ref(),
            &self.camera,
            &self.settings,
            highlight.as_deref(),
        );
        let extra =
            self.egui_renderer
                .update_buffers(device, queue, &mut encoder, &paint_jobs, &screen);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            self.egui_renderer
                .render(&mut pass.forget_lifetime(), &paint_jobs, &screen);
        }
        queue.submit(extra.into_iter().chain(std::iter::once(encoder.finish())));
        for id in &full.textures_delta.free {
            self.egui_renderer.free_texture(id);
        }
        // Every delta has been applied above.
        full.textures_delta.clear();
        let window_theme = full
            .viewport_output
            .values()
            .flat_map(|viewport| &viewport.commands)
            .filter_map(|command| match command {
                egui::ViewportCommand::SetTheme(theme) => Some(*theme),
                _ => None,
            })
            .next_back();

        if self.measure_fps {
            self.timer.tick(Instant::now());
        }

        FrameOutput {
            window_theme,
            actions,
            platform_output: full.platform_output,
        }
    }
}

/// The 3D view being read back for Copy View or Save View
/// ([`Viewer::start_capture`]): one frame, or for a transparent background
/// the view drawn on black and on white, where each pixel's opacity is how
/// much of the background it hides.
pub struct Capture {
    size: (u32, u32),
    frames: Vec<Readback>,
}

impl Capture {
    /// The view as RGBA8, once the browser has read it back.
    #[cfg(target_arch = "wasm32")]
    pub async fn read(self) -> Result<(u32, u32, Vec<u8>), String> {
        let mut frames = Vec::new();
        for f in self.frames {
            frames.push(f.read().await?);
        }
        Ok(Capture::finish(self.size, frames))
    }

    fn finish(size: (u32, u32), mut frames: Vec<Vec<u8>>) -> (u32, u32, Vec<u8>) {
        let pixels = match frames.as_mut_slice() {
            [black, white] => unblend(black, white),
            [frame] => {
                for p in frame.as_chunks_mut::<4>().0 {
                    p[3] = 255;
                }
                std::mem::take(frame)
            }
            _ => Vec::new(),
        };
        (size.0, size.1, pixels)
    }
}

/// Recovers colour and opacity from the same image drawn over black and
/// over white (sRGB bytes): opacity is 1 − (white − black), in linear light,
/// and the colour is the black image divided by it.
fn unblend(black: &[u8], white: &[u8]) -> Vec<u8> {
    use egui::ecolor::{gamma_u8_from_linear_f32, linear_f32_from_gamma_u8};
    let mut out = Vec::with_capacity(black.len());
    for (b, w) in black
        .as_chunks::<4>()
        .0
        .iter()
        .zip(white.as_chunks::<4>().0)
    {
        let lb = [0, 1, 2].map(|c| linear_f32_from_gamma_u8(b[c]));
        let lw = [0, 1, 2].map(|c| linear_f32_from_gamma_u8(w[c]));
        let alpha = (0..3)
            .map(|c| 1.0 - (lw[c] - lb[c]))
            .sum::<f32>()
            .clamp(0.0, 3.0)
            / 3.0;
        if alpha <= 1.0 / 512.0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        for c in lb {
            out.push(gamma_u8_from_linear_f32((c / alpha).min(1.0)));
        }
        out.push((alpha * 255.0).round() as u8);
    }
    out
}

/// The loader's warnings and the checks' findings, errors first.
fn issues(prepared: &Prepared, upload_note: Option<&str>) -> Vec<mv_core::check::Issue> {
    use mv_core::check::{Issue, Severity};
    let mut all: Vec<Issue> = prepared
        .scene
        .warnings
        .iter()
        .map(|w| Issue {
            severity: Severity::Warning,
            message: w.0.clone(),
            hint: Some("Found while loading."),
        })
        .chain(upload_note.map(|n| Issue {
            severity: Severity::Warning,
            message: n.to_owned(),
            hint: Some("Found while uploading to the GPU."),
        }))
        .chain(prepared.issues.iter().cloned())
        .collect();
    all.sort_by_key(|i| i.severity);
    all
}

/// The model's draws in the renderer's order: every instance's mesh
/// primitives.
fn draw_infos(scene: &mv_core::Scene) -> Vec<DrawInfo> {
    let n = scene.materials.len();
    let mut out = Vec::new();
    for (instance, inst) in scene.instances.iter().enumerate() {
        for (primitive, p) in scene.meshes[inst.mesh].primitives.iter().enumerate() {
            out.push(DrawInfo {
                instance,
                primitive,
                material: p.material.filter(|&m| m < n).unwrap_or(n),
            });
        }
    }
    out
}

/// Which nodes are `root` or below it.
fn subtree(scene: &mv_core::Scene, root: usize) -> Vec<bool> {
    let mut under = vec![false; scene.nodes.len()];
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if n >= under.len() || under[n] {
            continue;
        }
        under[n] = true;
        stack.extend(&scene.nodes[n].children);
    }
    under
}

/// The average colour of a texture (linear RGB), from its smallest level.
/// Its texels are sRGB (it is a base colour texture).
fn average_color(chain: &crate::prepare::MipChain) -> Option<[f32; 3]> {
    let level = chain.levels.last()?;
    let texels = level.as_chunks::<4>().0;
    if texels.is_empty() {
        return None;
    }
    let mut sum = [0.0f32; 3];
    for t in texels {
        for c in 0..3 {
            sum[c] += egui::ecolor::linear_f32_from_gamma_u8(t[c]);
        }
    }
    Some(sum.map(|s| s / texels.len() as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unblends_black_and_white() {
        // Opaque red; nothing; half-covering black (a shadow).
        let black = [255, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255];
        let half = egui::ecolor::gamma_u8_from_linear_f32(0.5);
        let white = [255, 0, 0, 255, 255, 255, 255, 255, half, half, half, 255];
        let out = unblend(&black, &white);
        assert_eq!(&out[0..4], &[255, 0, 0, 255]);
        assert_eq!(&out[4..8], &[0, 0, 0, 0]);
        assert_eq!(&out[8..11], &[0, 0, 0]);
        assert!((i32::from(out[11]) - 128).abs() <= 1, "{}", out[11]);
    }
}
