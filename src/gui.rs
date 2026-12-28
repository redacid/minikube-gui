use crate::about;
use crate::ai::Model;
use crate::assistant::{Call, Item, State, Talk};
use crate::github;
use crate::images::{NoImages, human_size};
use crate::info::Section;
use crate::nodes::{self, NewNodes, Node};
use crate::offers::Offers;
use crate::ops::{Action, MENU, Status};
use crate::picture::{self, Picture};
use crate::plan;
use crate::session::{LineKind, Session, line_kind};
use crate::settings::{self, Field, Form, GROUPS, Kind, Rgb, addon_hint, file_url, toggle_item};
use crate::storage::{self, StorageClass};
use crate::tools::{self, ToolInfo};
use crate::update;
use anyhow::{Result, anyhow};
use eframe::egui::{self, Align, AtomExt, Color32, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Ui, Vec2};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

const BACKGROUND: Color32 = Color32::from_rgb(15, 18, 26);
const SIDEBAR: Color32 = Color32::from_rgb(20, 24, 35);
const CARD: Color32 = Color32::from_rgb(26, 31, 44);
const INPUT: Color32 = Color32::from_rgb(16, 20, 30);
const BORDER: Color32 = Color32::from_rgb(50, 58, 78);
const TEXT: Color32 = Color32::from_rgb(226, 232, 240);
const MUTED: Color32 = Color32::from_rgb(148, 160, 180);
const ACCENT: Color32 = Color32::from_rgb(96, 165, 250);
const OK: Color32 = Color32::from_rgb(74, 222, 128);
const WARN: Color32 = Color32::from_rgb(251, 191, 36);
const ERROR: Color32 = Color32::from_rgb(248, 113, 113);

const ASSISTANT_INTRO: &str = "Describe in your own words what you need, for example:

  •  Why does the pod web not start?
  •  Install PostgreSQL with a 5 GB volume into the namespace shop
  •  Give new clusters 24 GB of memory and switch on the dashboard

It looks at the cluster by itself. Before any change it shows the command, and you decide.
What you write, your pictures and what the commands print are sent to the model named above.";

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Cluster,
    Nodes,
    Images,
    Tools,
    Assistant,
    Settings,
    About,
}

/// What is open and typed on the page of the assistant.
#[derive(Default)]
struct Chat {
    question: String,
    /// Puts the cursor into the field, once it is drawn: a click elsewhere takes it away first.
    focus: bool,
    /// Conversation that gets a new name, and the name.
    renaming: Option<(String, String)>,
    /// Conversation the user is asked about.
    deleting: Option<Talk>,
    /// Answer of the file dialog while it is open.
    dialog: Option<Receiver<Vec<PathBuf>>>,
    /// Picture shown large.
    large: Option<Picture>,
    thumbs: Thumbs,
}

/// Copies of pictures on the graphics card, by where the picture is and by size. They are unpacked in the background.
#[derive(Default)]
struct Thumbs(HashMap<(usize, u32), Thumb>);

struct Thumb {
    /// Keeps its place in memory from being used by another one.
    _of: Picture,
    pixels: Receiver<Option<egui::ColorImage>>,
    texture: Option<egui::TextureHandle>,
}

impl Thumbs {
    fn get(&mut self, ctx: &egui::Context, picture: &Picture, side: u32) -> Option<egui::TextureHandle> {
        let key = (std::sync::Arc::as_ptr(&picture.data) as usize, side);
        if self.0.len() > 200 && !self.0.contains_key(&key) {
            self.0.clear();
        }
        let thumb = self.0.entry(key).or_insert_with(|| {
            let (tx, pixels) = channel();
            let (ctx, copy) = (ctx.clone(), picture.clone());
            std::thread::spawn(move || {
                let small = copy.small(side).map(|(size, rgba)| egui::ColorImage::from_rgba_unmultiplied(size, &rgba));
                let _ = tx.send(small);
                ctx.request_repaint();
            });
            Thumb { _of: picture.clone(), pixels, texture: None }
        });
        if let Ok(Some(pixels)) = thumb.pixels.try_recv() {
            thumb.texture = Some(ctx.load_texture("picture", pixels, egui::TextureOptions::LINEAR));
        }
        thumb.texture.clone()
    }

    /// The picture inside `room`, or its name while there is nothing to show. Returns whether it was clicked.
    fn show(&mut self, ui: &mut Ui, picture: &Picture, room: Vec2) -> bool {
        let Some(texture) = self.get(ui.ctx(), picture, 480) else {
            ui.colored_label(MUTED, format!("Picture: {}", picture.name));
            return false;
        };
        let image = egui::Image::new(&texture).fit_to_exact_size(room).maintain_aspect_ratio(true).corner_radius(8);
        ui.add(image.sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&picture.name).clicked()
    }
}

/// What is typed and ticked on the images page.
#[derive(Default)]
struct ImagePicks {
    /// Ids of cluster images.
    cluster: HashSet<String>,
    /// Names of host images.
    host: HashSet<String>,
    pull: String,
    archive: String,
}

struct Gui {
    logo: egui::TextureHandle,
    session: Session,
    confirm: Option<(Action, String)>,
    /// Action whose plan is open on the cluster page, with its own copy of the settings.
    review: Option<(Action, Result<Form, String>)>,
    page: Page,
    form: Result<Form, String>,
    /// Outcome of the last save.
    message: Option<Result<String, String>>,
    /// Open settings tab, an index into `GROUPS`.
    tab: usize,
    picks: ImagePicks,
    new_nodes: NewNodes,
    /// Versions typed or chosen on the tools page, in the order of `TOOLS`.
    versions: [String; tools::TOOLS.len()],
    /// Answer of the ISO file dialog while it is open.
    iso_dialog: Option<Receiver<PathBuf>>,
    chat: Chat,
}

pub fn run(config: Option<PathBuf>, page: Page) -> Result<()> {
    let logo = eframe::icon_data::from_png_bytes(include_bytes!("../packaging/icon.png"))?;
    let picture = egui::ColorImage::from_rgba_unmultiplied([logo.width as usize, logo.height as usize], &logo.rgba);
    let options = eframe::NativeOptions {
        // On Wayland the icon comes from the menu entry of this name.
        viewport: egui::ViewportBuilder::default().with_icon(logo).with_app_id("mkctl").with_inner_size([1180.0, 780.0]).with_min_inner_size([860.0, 560.0]),
        ..Default::default()
    };
    let mut session = Session::new(config);
    session.assistant.restore();
    if page == Page::Images {
        session.load_images();
    }
    if page == Page::Tools {
        session.load_tools();
    }
    if page == Page::About {
        session.load_stars();
    }
    let form = session.form();
    let start = move |cc: &eframe::CreationContext<'_>| {
        apply_theme(&cc.egui_ctx);
        let small = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
        let logo = cc.egui_ctx.load_texture("logo", picture, small);
        let app = Gui { logo, session, confirm: None, review: None, page, form, message: None, tab: 0, picks: ImagePicks::default(), chat: Chat::default(), new_nodes: NewNodes::default(), versions: Default::default(), iso_dialog: None };
        Ok(Box::new(app) as Box<dyn eframe::App>)
    };
    eframe::run_native("mkctl", options, Box::new(start)).map_err(|e| anyhow!("{e}"))
}

fn apply_theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(12.0, 6.0);
        style.spacing.interact_size.y = 30.0;
        let v = &mut style.visuals;
        v.panel_fill = BACKGROUND;
        v.window_fill = CARD;
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.window_corner_radius = CornerRadius::same(14);
        v.menu_corner_radius = CornerRadius::same(10);
        v.extreme_bg_color = INPUT;
        v.weak_text_color = Some(MUTED);
        v.hyperlink_color = ACCENT;
        v.warn_fg_color = WARN;
        v.error_fg_color = ERROR;
        v.selection.bg_fill = Color32::from_rgb(37, 78, 140);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        let w = &mut v.widgets;
        for (widget, fill, border) in [
            (&mut w.noninteractive, CARD, BORDER),
            (&mut w.inactive, Color32::from_rgb(38, 45, 63), BORDER),
            (&mut w.hovered, Color32::from_rgb(50, 60, 84), ACCENT),
            (&mut w.active, Color32::from_rgb(60, 72, 100), ACCENT),
            (&mut w.open, Color32::from_rgb(50, 60, 84), ACCENT),
        ] {
            widget.corner_radius = CornerRadius::same(8);
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.bg_stroke = Stroke::new(1.0, border);
            widget.fg_stroke = Stroke::new(1.0, TEXT);
            widget.expansion = 0.0;
        }
    });
}

fn rgb((r, g, b): Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// `color` mixed into the card background.
fn tint(color: Color32, amount: f32) -> Color32 {
    CARD.lerp_to_gamma(color, amount)
}

/// A rounded box with a colored strip on its left edge.
fn card(ui: &mut Ui, color: Color32, add: impl FnOnce(&mut Ui)) -> egui::Response {
    let response = Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, tint(color, 0.3)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin { left: 18, right: 14, top: 12, bottom: 14 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        })
        .response;
    let mut strip = response.rect;
    strip.set_width(5.0);
    ui.painter().rect_filled(strip, CornerRadius { nw: 12, sw: 12, ne: 0, se: 0 }, color);
    response
}

/// The icon in a place of the same width in every button, so that the texts line up.
fn icon(icon: &str, color: Color32) -> egui::Atom<'static> {
    RichText::new(icon).size(15.0).color(color).atom_size(Vec2::new(18.0, 16.0))
}

/// The font has the icons in one color only, so they are painted in `color`.
fn icon_button(symbol: &str, color: Color32, text: &str) -> egui::Button<'static> {
    egui::Button::new((icon(symbol, color), RichText::new(text)))
}

fn filled_button(symbol: &str, text: &str, color: Color32) -> egui::Button<'static> {
    let text = RichText::new(text).color(BACKGROUND).strong();
    egui::Button::new((icon(symbol, BACKGROUND), text)).fill(color).stroke(Stroke::NONE)
}

/// A round button with a drawing around its center.
fn round_button(ui: &mut Ui, enabled: bool, fill: Color32, text: &str, draw: impl FnOnce(&egui::Painter, egui::Pos2, Color32)) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(34.0), sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    let ink = if fill == BORDER { TEXT } else { BACKGROUND };
    let (fill, ink) = match enabled {
        false => (BORDER, MUTED),
        true if response.hovered() || response.has_focus() => (fill.lerp_to_gamma(Color32::WHITE, 0.25), ink),
        true => (fill, ink),
    };
    let radius = if response.is_pointer_button_down_on() { 15.5 } else { 17.0 };
    ui.painter().circle_filled(rect.center(), radius, fill);
    draw(ui.painter(), rect.center(), ink);
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(text) } else { response }
}

fn lines(painter: &egui::Painter, center: egui::Pos2, color: Color32, lines: &[&[(f32, f32)]]) {
    let stroke = egui::epaint::PathStroke::new(2.4, color);
    for line in lines {
        painter.line(line.iter().map(|(x, y)| center + egui::vec2(*x, *y)).collect(), stroke.clone());
    }
}

fn toggle(ui: &mut Ui, on: &mut bool, label: &str, color: Color32) {
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(40.0, 22.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, label));
    let t = ui.ctx().animate_bool(response.id, *on);
    let border = if response.hovered() || response.has_focus() { TEXT } else { BORDER };
    ui.painter().rect(rect, 11.0, INPUT.lerp_to_gamma(color, t), Stroke::new(1.0, border), egui::StrokeKind::Inside);
    let x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, t);
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 7.0, if *on { BACKGROUND } else { MUTED });
}

impl eframe::App for Gui {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.session.poll();
        self.poll_iso_dialog();
        if std::mem::take(&mut self.session.settings_changed) {
            match (&mut self.form, self.session.form()) {
                (Ok(old), Ok(new)) => old.rebase(new),
                (form, new) => *form = new,
            }
        }
        // Closing would cut a running step off from its output.
        if self.session.changing() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let busy = self.session.running.is_some() || self.session.assistant.busy() || self.session.assistant.attaching > 0 || self.session.status.is_none();
        ctx.request_repaint_after(Duration::from_millis(if busy { 100 } else { 1000 }));
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let side = Frame::new().fill(SIDEBAR).inner_margin(Margin::same(14));
        egui::Panel::left("nav").resizable(false).exact_size(190.0).frame(side).show(ui, |ui| self.navigation(ui));
        match self.page {
            Page::Cluster => self.cluster_page(ui),
            Page::Nodes => self.nodes_page(ui),
            Page::Images => self.images_page(ui),
            Page::Tools => self.tools_page(ui),
            Page::Assistant => self.assistant_page(ui),
            Page::Settings => self.settings_page(ui),
            Page::About => self.about_page(ui),
        }
        self.confirm_dialog(ui.ctx());
        // eframe opens links only with one more library.
        let mut links = vec![];
        ui.ctx().output_mut(|o| {
            o.commands.retain(|c| match c {
                egui::OutputCommand::OpenUrl(link) => {
                    links.push(link.url.clone());
                    false
                }
                _ => true,
            });
        });
        links.iter().for_each(|url| _ = self.session.browse(url));
    }
}

impl Gui {
    fn navigation(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add(egui::Image::new(&self.logo).fit_to_exact_size(Vec2::splat(44.0)));
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new("mkctl").size(24.0).strong().color(ACCENT));
                ui.label(RichText::new("minikube manager").size(11.0).color(MUTED));
            });
        });
        ui.add_space(16.0);
        let unsaved = self.form.as_ref().is_ok_and(Form::dirty);
        for (page, title, symbol, color) in [
            (Page::Cluster, "Cluster", "🏠", settings::BLUE),
            (Page::Nodes, "Nodes", "🖧", settings::GREEN),
            (Page::Images, "Images", "📦", settings::ORANGE),
            (Page::Tools, "Tools", "🔧", settings::CYAN),
            (Page::Assistant, "Assistant", "💬", settings::PINK),
            (Page::Settings, "Settings", "⚙", settings::PURPLE),
            (Page::About, "About", "ℹ", settings::YELLOW),
        ] {
            let active = self.page == page;
            let title = if page == Page::Settings && unsaved { format!("{title}  •") } else { title.to_string() };
            let text = RichText::new(title).size(15.0).color(if active { ACCENT } else { TEXT });
            let fill = if active { tint(ACCENT, 0.18) } else { Color32::TRANSPARENT };
            let button = egui::Button::new((icon(symbol, rgb(color)), text, egui::Atom::grow())).fill(fill).stroke(Stroke::NONE).min_size(Vec2::new(162.0, 38.0));
            if ui.add(button).clicked() && !active {
                self.page = page;
                // Settings may change meanwhile, and this copy would undo that.
                self.review = None;
                if page == Page::Images {
                    self.session.load_images();
                }
                if page == Page::Tools {
                    self.session.load_tools();
                }
                if page == Page::About {
                    self.session.load_stars();
                }
                if page == Page::Settings {
                    self.session.retry_offers();
                }
                if self.form.is_err() {
                    self.form = self.session.form();
                }
            }
        }
        ui.with_layout(egui::Layout::bottom_up(Align::Min), |ui| {
            let (color, text) = match &self.session.status {
                None => (MUTED, "Checking..."),
                Some(Err(_)) => (ERROR, "Config error"),
                Some(Ok(s)) if s.running => (OK, "Running"),
                Some(Ok(_)) => (MUTED, "Not running"),
            };
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                ui.painter().circle_filled(rect.center(), 5.0, color);
                ui.colored_label(color, text);
            });
            self.star_button(ui);
            if self.session.updated {
                self.restart_button(ui);
            } else if let Some(new) = self.session.new_version() {
                let button = icon_button("⬆", rgb(settings::GREEN), &format!("Update to {}", new.version));
                if ui.add(button).on_hover_text("A new version of mkctl. Shows first what will be done").clicked() {
                    self.request(Action::Update(new.clone()));
                }
            }
        });
    }

    /// The number of stars, and the page where the user can add one.
    fn star_button(&mut self, ui: &mut Ui) {
        let stars = self.session.stars.map(|n| n.to_string()).unwrap_or_default();
        let content = (icon("⭐", rgb(settings::YELLOW)), "Star on GitHub", egui::Atom::grow(), RichText::new(stars).strong());
        if ui.add(egui::Button::new(content).min_size(Vec2::new(162.0, 32.0))).on_hover_text("Opens the page of mkctl, where you can give it a star").clicked() {
            self.session.browse(about::SOURCE);
        }
    }

    fn about_page(&mut self, ui: &mut Ui) {
        self.output_panel(ui);
        let page = Frame::new().fill(BACKGROUND).inner_margin(Margin::symmetric(18, 14));
        egui::CentralPanel::default().frame(page).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                ui.label(RichText::new("About").size(22.0).strong());
                card(ui, rgb(settings::YELLOW), |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::Image::new(&self.logo).fit_to_exact_size(Vec2::splat(72.0)));
                        ui.vertical(|ui| {
                            ui.label(RichText::new("mkctl").size(24.0).strong().color(ACCENT));
                            ui.colored_label(MUTED, format!("Version {}, license {}", update::CURRENT, about::LICENSE));
                        });
                    });
                    ui.add_space(6.0);
                    ui.label(about::TEXT);
                    ui.add_space(6.0);
                    egui::Grid::new("links").spacing([16.0, 8.0]).show(ui, |ui| {
                        for (name, url) in [("Documentation", about::docs()), ("Source code", about::SOURCE.into())] {
                            ui.label(name);
                            ui.hyperlink(url);
                            ui.end_row();
                        }
                    });
                });
                self.update_card(ui);
            });
        });
    }

    fn restart_button(&mut self, ui: &mut Ui) {
        // Changes that are not saved would be lost.
        let unsaved = self.form.as_ref().is_ok_and(Form::dirty);
        let ready = self.session.running.is_none() && !unsaved;
        let button = ui.add_enabled(ready, filled_button("🔄", "Restart mkctl", rgb(settings::GREEN)));
        let button = button.on_hover_text("Starts the new version").on_disabled_hover_text("Save or revert the settings first");
        if button.clicked() {
            match update::restart().and_then(|mut c| Ok(c.spawn()?)) {
                Ok(_) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                Err(e) => self.session.log.push(format!("ERROR: {e:#}")),
            }
        }
    }

    /// The version of mkctl itself on the page with the tools.
    fn update_card(&mut self, ui: &mut Ui) {
        let color = rgb(settings::GREEN);
        card(ui, color, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.label(RichText::new("mkctl").color(color).strong().size(15.0));
            ui.horizontal(|ui| {
                ui.label(RichText::new(update::CURRENT).strong());
                match &self.session.update {
                    _ if self.session.updated => ui.colored_label(OK, "The new version is installed and works after a restart"),
                    _ if self.session.update_checking => ui.spinner(),
                    None => ui.colored_label(MUTED, "Not checked for a new version yet"),
                    Some(Ok(None)) => ui.colored_label(OK, "the newest version"),
                    Some(Ok(Some(new))) => {
                        ui.colored_label(WARN, format!("{} is available", new.version));
                        ui.hyperlink_to("What is new", &new.page)
                    }
                    Some(Err(e)) => ui.colored_label(ERROR, e),
                };
            });
            ui.horizontal(|ui| {
                if self.session.updated {
                    return self.restart_button(ui);
                }
                if let Some(new) = self.session.new_version().cloned() {
                    let idle = self.session.running.is_none();
                    if ui.add_enabled(idle, filled_button("⬆", &format!("Update to {}", new.version), color)).clicked() {
                        self.request(Action::Update(new));
                    }
                }
                let check = icon_button("🔄", rgb(settings::CYAN), "Check for updates");
                if ui.add_enabled(!self.session.update_checking, check).clicked() {
                    self.session.check_update(true);
                }
            });
        });
    }

    fn cluster_page(&mut self, ui: &mut Ui) {
        let page = Frame::new().fill(BACKGROUND).inner_margin(Margin::same(14));
        egui::Panel::left("actions").resizable(false).exact_size(270.0).show_separator_line(false).frame(page).show(
            ui,
            |ui| {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.menu(ui));
            },
        );
        self.output_panel(ui);
        egui::CentralPanel::default().frame(page).show(ui, |ui| {
            if self.review.is_some() {
                self.review(ui);
            } else {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.status(ui));
            }
        });
    }

    /// What the chosen action will do and the settings it uses, with the button that runs it.
    fn review(&mut self, ui: &mut Ui) {
        let Some((action, form)) = &mut self.review else { return };
        let color = MENU.iter().find(|m| m.2.iter().any(|a| a.title() == action.title())).map_or(ACCENT, |m| rgb(m.1));
        let mut close = false;
        let mut run = false;
        let plan = match form {
            Ok(form) => self.session.plan(action, form),
            Err(e) => Some(Err(e.clone())),
        };
        let bar = Frame::new().inner_margin(Margin::symmetric(0, 8));
        egui::Panel::bottom("review").resizable(false).show_separator_line(false).frame(bar).show(ui, |ui| {
            ui.horizontal(|ui| {
                let ready = matches!(plan, Some(Ok(_))) && self.session.running.is_none();
                run = ui.add_enabled(ready, filled_button(action.icon().symbol, action.title(), color)).clicked();
                close = ui.add(icon_button("✖", WARN, "Cancel")).clicked();
                if form.as_ref().is_ok_and(Form::dirty)
                    && let Ok(path) = self.session.save_path()
                {
                    ui.colored_label(WARN, format!("The changed settings will be saved to {}", tools::short(&path)));
                }
            });
        });
        egui::ScrollArea::vertical().id_salt(action.title()).auto_shrink(false).show(ui, |ui| {
            card(ui, color, |ui| {
                ui.label(RichText::new(action.title()).color(color).strong().size(17.0));
                ui.label(RichText::new("What will be done").strong());
                match &plan {
                    None => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.colored_label(MUTED, "Reading the current state...");
                        });
                    }
                    Some(Err(e)) => {
                        ui.colored_label(ERROR, e);
                    }
                    Some(Ok(plan)) => {
                        for (i, step) in plan.steps.iter().enumerate() {
                            ui.label(format!("{}.  {step}", i + 1));
                        }
                        for warning in &plan.warnings {
                            ui.colored_label(WARN, warning);
                        }
                    }
                }
            });
            let fields: Vec<_> = plan::settings_of(action).unwrap_or_default().iter().filter_map(|k| settings::field(k)).collect();
            let Ok(form) = form else { return };
            if fields.is_empty() {
                return;
            }
            card(ui, color, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                ui.label(RichText::new("Settings").strong());
                setting_fields(ui, &fields, form, color, &self.session.status, None, &[]);
                if let Action::DiskExtend { backup, .. } = action {
                    ui.horizontal(|ui| {
                        toggle(ui, backup, "Back up the disk first", color);
                        ui.colored_label(MUTED, "Back up the disk first");
                    });
                }
            });
        });
        if run
            && let Some((action, Ok(mut form))) = self.review.take()
        {
            match self.session.save_and_start(action.clone(), &mut form) {
                Ok(()) => {
                    if let (Ok(old), Ok(new)) = (&mut self.form, self.session.form()) {
                        old.rebase(new);
                    }
                }
                Err(e) => {
                    self.session.log.push(format!("ERROR: {e}"));
                    self.review = Some((action, Ok(form)));
                }
            }
        }
        if close {
            self.review = None;
        }
    }

    fn output_panel(&self, ui: &mut Ui) {
        let frame = Frame::new().fill(BACKGROUND).inner_margin(Margin::same(14));
        egui::Panel::bottom("output").resizable(true).default_size(190.0).min_size(110.0).frame(frame).show(ui, |ui| {
            self.output(ui);
        });
    }

    /// Runs the action, or first shows its plan or a question if it has one.
    fn request(&mut self, action: Action) {
        if plan::settings_of(&action).is_some() {
            self.session.load_facts(&action);
            // The only one that shows a plan.
            self.page = Page::Cluster;
            self.review = Some((action, self.session.form()));
            return;
        }
        match self.session.confirmation(&action) {
            Some(question) => self.confirm = Some((action, question)),
            None => self.session.start(action),
        }
    }

    /// Opens the system file dialog on its own thread, so that the window keeps working.
    fn open_iso_dialog(&mut self, ctx: &egui::Context) {
        let current = self.form.as_ref().ok().and_then(|f| f.values.get("iso_url")).cloned().unwrap_or_default();
        let folder = current.strip_prefix("file://").and_then(|p| Path::new(p).parent()).map(Path::to_path_buf);
        let (tx, rx) = channel();
        self.iso_dialog = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new().set_title("Choose a minikube ISO").add_filter("ISO images", &["iso"]);
            if let Some(folder) = folder.filter(|f| f.is_dir()) {
                dialog = dialog.set_directory(folder);
            }
            if let Some(path) = dialog.pick_file() {
                let _ = tx.send(path);
            }
            drop(tx);
            ctx.request_repaint();
        });
    }

    fn poll_iso_dialog(&mut self) {
        let Some(dialog) = &self.iso_dialog else { return };
        match dialog.try_recv() {
            Err(TryRecvError::Empty) => return,
            // Cancelled.
            Err(TryRecvError::Disconnected) => {}
            Ok(path) => match (path.to_str(), &mut self.form) {
                (Some(path), Ok(form)) => form.set_iso(file_url(path)),
                _ => self.message = Some(Err("The path of the chosen file is not UTF-8".into())),
            },
        }
        self.iso_dialog = None;
    }

    fn nodes_page(&mut self, ui: &mut Ui) {
        self.output_panel(ui);
        let page = Frame::new().fill(BACKGROUND).inner_margin(Margin::symmetric(18, 14));
        let mut wanted = None;
        egui::CentralPanel::default().frame(page).show(ui, |ui| {
            ui.label(RichText::new("Nodes").size(22.0).strong());
            let status = match &self.session.status {
                None => {
                    ui.spinner();
                    return;
                }
                Some(Err(e)) => {
                    ui.colored_label(ERROR, e);
                    return;
                }
                Some(Ok(status)) if status.nodes.is_empty() => {
                    ui.colored_label(MUTED, "Nodes are shown while the cluster is running.");
                    return;
                }
                Some(Ok(status)) => status,
            };
            let idle = self.session.running.is_none();
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                let color = rgb(settings::GREEN);
                card(ui, color, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.label(RichText::new("Add nodes").color(color).strong().size(15.0));
                    let new = &mut self.new_nodes;
                    let allowed = nodes::can_add_control_plane(&status.nodes);
                    new.control_plane &= allowed;
                    ui.horizontal(|ui| {
                        ui.colored_label(MUTED, "Count");
                        ui.add(egui::DragValue::new(&mut new.count).range(1..=nodes::MAX_ADD));
                        ui.colored_label(MUTED, "CPUs");
                        ui.add(egui::DragValue::new(&mut new.cpus).range(1..=256));
                        ui.colored_label(MUTED, "Memory");
                        let memory = egui::DragValue::new(&mut new.memory_mb).speed(64).suffix(" MB");
                        ui.add(memory.range(nodes::MIN_MEMORY_MB..=1_048_576));
                        ui.selectable_value(&mut new.control_plane, false, "Worker");
                        ui.add_enabled_ui(allowed, |ui| {
                            ui.selectable_value(&mut new.control_plane, true, "Control plane")
                                .on_disabled_hover_text("Needs a cluster deployed with high availability");
                        });
                        if ui.add_enabled(idle, filled_button("➕", "Add", color)).clicked() {
                            wanted = Some(Action::NodeAdd(*new));
                        }
                    });
                    ui.colored_label(MUTED, "Drag a number or click it to type. Each node is a separate VM.");
                });
                for pair in status.nodes.chunks(2) {
                    ui.columns(2, |cols| {
                        for (col, node) in cols.iter_mut().zip(pair) {
                            if node_card(col, node, idle) {
                                wanted = Some(Action::NodeRemove(node.name.clone()));
                            }
                        }
                    });
                }
            });
        });
        if let Some(action) = wanted {
            self.request(action);
        }
    }

    fn tools_page(&mut self, ui: &mut Ui) {
        let mut change_dir = false;
        self.output_panel(ui);
        let page = Frame::new().fill(BACKGROUND).inner_margin(Margin::symmetric(18, 14));
        let mut wanted = None;
        egui::CentralPanel::default().frame(page).show(ui, |ui| {
            ui.label(RichText::new("Tools").size(22.0).strong());
            let dir = self.form.as_ref().map_or("", |f| f.saved("install_dir"));
            ui.horizontal(|ui| {
                ui.colored_label(MUTED, format!("Programs on this computer. The chosen version goes to {dir}"));
                change_dir = ui.link("Change").clicked();
            });
            for warning in tools::dir_warnings(&tools::search_dirs(), dir) {
                ui.colored_label(WARN, warning);
            }
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                self.update_card(ui);
                let tools = match &self.session.tools {
                    None => {
                        ui.spinner();
                        return;
                    }
                    Some(Err(e)) => {
                        ui.colored_label(ERROR, e);
                        return;
                    }
                    Some(Ok(tools)) => tools,
                };
                let idle = self.session.running.is_none();
                let colors = [settings::BLUE, settings::CYAN, settings::PURPLE, settings::ORANGE, settings::PINK];
                for ((info, version), color) in tools.iter().zip(&mut self.versions).zip(colors) {
                    if tool_card(ui, info, version, rgb(color), idle) {
                        let version = if version.is_empty() { "latest" } else { version.as_str() };
                        wanted = Some(Action::InstallTools(vec![(info.tool, version.into())]));
                    }
                }
            });
        });
        if change_dir {
            self.page = Page::Settings;
            self.tab = GROUPS.len() - 1;
        }
        if let Some(action) = wanted {
            self.request(action);
        }
    }

    fn images_page(&mut self, ui: &mut Ui) {
        self.output_panel(ui);
        let page = Frame::new().fill(BACKGROUND).inner_margin(Margin::symmetric(18, 14));
        let mut wanted = None;
        let mut refresh = false;
        egui::CentralPanel::default().frame(page).show(ui, |ui| {
            let idle = self.session.running.is_none();
            let picks = &mut self.picks;
            ui.horizontal(|ui| {
                ui.label(RichText::new("Images").size(22.0).strong());
                refresh = ui.add_enabled(!self.session.images_loading, icon_button("🔄", rgb(settings::CYAN), "Refresh")).clicked();
                if self.session.images_loading {
                    ui.spinner();
                }
            });
            let images = match &self.session.images {
                None => return,
                Some(Err(e)) => {
                    ui.colored_label(ERROR, e);
                    return;
                }
                Some(Ok(images)) => images,
            };
            // Everything here but the lists needs a running cluster.
            let idle = idle && images.cluster.is_ok();
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                if let Err(why) = &images.cluster {
                    let (color, text) = match why {
                        NoImages::Down(why) => (WARN, why),
                        NoImages::Failed(e) => (ERROR, e),
                    };
                    card(ui, color, |ui| {
                        ui.label(text);
                        ui.colored_label(MUTED, "Until then only the images on this host are shown.");
                    });
                }
                ui.columns(2, |cols| {
                    let color = rgb(settings::CYAN);
                    card(&mut cols[0], color, |ui| {
                        ui.label(RichText::new("Pull from a registry").color(color).strong().size(15.0));
                        let hint = "nginx:1.29 or ghcr.io/owner/app:tag";
                        if let Some(name) = text_and_button(ui, &mut picks.pull, hint, ("⬇", color, "Pull"), idle) {
                            wanted = Some(Action::ImagePull(name));
                        }
                    });
                    let color = rgb(settings::PURPLE);
                    card(&mut cols[1], color, |ui| {
                        ui.label(RichText::new("Load an archive (docker save)").color(color).strong().size(15.0));
                        let hint = "/path/to/image.tar";
                        if let Some(path) = text_and_button(ui, &mut picks.archive, hint, ("📦", color, "Load"), idle) {
                            wanted = Some(Action::ImageLoadArchive(path.into()));
                        }
                    });
                });

                let color = rgb(settings::ORANGE);
                card(ui, color, |ui| {
                    let host = match &images.host {
                        Ok(host) => host.as_slice(),
                        Err(e) => {
                            ui.colored_label(ERROR, format!("Cannot list Docker images on this host: {e}"));
                            &[]
                        }
                    };
                    let chosen: Vec<_> =
                        host.iter().map(|i| i.name.clone()).filter(|n| picks.host.contains(n)).collect();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Docker images on this host").color(color).strong().size(15.0));
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            let label = format!("Load selected ({})", chosen.len());
                            if ui.add_enabled(idle && !chosen.is_empty(), filled_button("📥", &label, color)).clicked() {
                                wanted = Some(Action::ImageLoad(chosen));
                            }
                        });
                    });
                    for image in host {
                        image_row(ui, &mut picks.host, &image.name, &image.name, &image.size, None);
                    }
                });

                let Ok(cluster) = &images.cluster else { return };
                let color = rgb(settings::BLUE);
                card(ui, color, |ui| {
                    let unused = || cluster.iter().filter(|i| !i.used);
                    let chosen: Vec<_> = unused().filter(|i| picks.cluster.contains(&i.id)).cloned().collect();
                    let total = human_size(cluster.iter().map(|i| i.size).sum());
                    ui.horizontal(|ui| {
                        let title = format!("In the cluster: {} images, {total}", cluster.len());
                        ui.label(RichText::new(title).color(color).strong().size(15.0));
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            let label = format!("Delete selected ({})", chosen.len());
                            if ui.add_enabled(idle && !chosen.is_empty(), filled_button("🗑", &label, ERROR)).clicked() {
                                wanted = Some(Action::ImageRemove(chosen));
                            }
                            if ui.add_enabled(unused().count() > 0, icon_button("☑", WARN, "Select unused")).clicked() {
                                picks.cluster = unused().map(|i| i.id.clone()).collect();
                            }
                        });
                    });
                    for i in cluster {
                        image_row(ui, &mut picks.cluster, &i.id, i.name(), &human_size(i.size), Some(i.used));
                    }
                });
            });
        });
        if refresh {
            self.session.load_images();
        }
        if let Some(action) = wanted {
            self.request(action);
        }
    }

    fn menu(&mut self, ui: &mut Ui) {
        let mut wanted = None;
        for (group, color, actions) in MENU {
            let color = rgb(*color);
            card(ui, color, |ui| {
                ui.label(RichText::new(*group).color(color).strong().size(15.0));
                for action in *actions {
                    let look = action.icon();
                    let atoms = (icon(look.symbol, rgb(look.color)), RichText::new(action.title()), egui::Atom::grow());
                    let button = egui::Button::new(atoms).min_size(Vec2::new(ui.available_width(), 30.0));
                    if ui.add_enabled(self.session.running.is_none(), button).clicked() {
                        wanted = Some(action.clone());
                    }
                }
            });
        }
        if let Some(action) = wanted {
            self.request(action);
        }
    }

    fn status(&self, ui: &mut Ui) {
        let running = matches!(&self.session.status, Some(Ok(s)) if s.running);
        card(ui, if running { OK } else { MUTED }, |ui| match &self.session.status {
            None => {
                ui.spinner();
            }
            Some(Err(e)) => {
                ui.colored_label(ERROR, e);
            }
            Some(Ok(s)) => {
                ui.spacing_mut().interact_size.y = 18.0;
                egui::Grid::new("status").num_columns(2).spacing([20.0, 6.0]).show(ui, |ui| {
                    for (name, value) in &s.rows {
                        ui.colored_label(MUTED, *name);
                        ui.label(value);
                        ui.end_row();
                    }
                });
                for w in &s.warnings {
                    ui.colored_label(WARN, w);
                }
            }
        });
        if let Some(Ok(s)) = &self.session.status {
            // Short cards side by side, each column filled from the top.
            ui.columns(2, |cols| {
                for (i, section) in s.sections.iter().enumerate() {
                    section_card(&mut cols[i % 2], section);
                }
            });
        }
    }

    fn output(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Output").strong().size(15.0));
            if let Some(action) = &self.session.running {
                ui.spinner();
                ui.label(action.title());
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui.add(icon_button("🗐", ACCENT, "Copy")).clicked() {
                    ui.ctx().copy_text(self.session.log.join("\n"));
                }
            });
        });
        let frame = Frame::new()
            .fill(INPUT)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(12));
        frame.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            egui::ScrollArea::both().auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
                if self.session.log.is_empty() {
                    ui.colored_label(MUTED, "Command output appears here.");
                }
                for line in &self.session.log {
                    let text = RichText::new(line).monospace();
                    let text = match line_kind(line) {
                        LineKind::Heading => text.strong(),
                        LineKind::Command => text.color(ACCENT),
                        LineKind::Ok => text.color(OK),
                        LineKind::Error => text.color(ERROR),
                        LineKind::Plain => text,
                    };
                    ui.add(egui::Label::new(text).extend());
                }
            });
        });
    }

    fn assistant_page(&mut self, ui: &mut Ui) {
        let pink = rgb(settings::PINK);
        self.talk_dialogs(ui.ctx());
        self.take_pictures(ui);
        let side = Frame::new().fill(SIDEBAR).inner_margin(Margin::symmetric(10, 14)).stroke(Stroke::new(1.0, BACKGROUND));
        egui::Panel::left("talks").resizable(true).default_size(220.0).size_range(160.0..=340.0).frame(side).show(ui, |ui| self.talks(ui));
        // The upper edge can be dragged. The limit leaves room for the conversation in a small window.
        let highest = (ui.available_height() * 0.6).max(160.0);
        let panel = egui::Panel::bottom("question").resizable(true).default_size(150.0).size_range(116.0..=highest);
        let bar = Frame::new().fill(BACKGROUND).inner_margin(Margin { left: 18, right: 18, top: 6, bottom: 14 });
        panel.frame(bar).show(ui, |ui| self.composer(ui, pink));
        let page = Frame::new().fill(BACKGROUND).inner_margin(Margin::same(18));
        egui::CentralPanel::default().frame(page).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Assistant");
                ui.colored_label(MUTED, self.session.assistant_name());
                if ui.link("Change").clicked() {
                    self.page = Page::Settings;
                    self.tab = settings::GROUPS.iter().position(|g| g.title == "Assistant").unwrap_or(0);
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(self.session.assistant.title()).color(MUTED)).truncate());
                });
            });
            let mut decision = None;
            let page_height = ui.available_height();
            egui::ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                let assistant = &self.session.assistant;
                if assistant.items.is_empty() {
                    ui.colored_label(MUTED, ASSISTANT_INTRO);
                }
                for (i, item) in assistant.items.iter().enumerate() {
                    match item {
                        Item::User(text) => {
                            card(ui, ACCENT, |ui| _ = ui.label(text));
                        }
                        Item::Picture(n) => {
                            if let Some((_, picture)) = assistant.pictures.get(*n)
                                && self.chat.thumbs.show(ui, picture, Vec2::new(320.0, 220.0))
                            {
                                self.chat.large = Some(picture.clone());
                            }
                        }
                        Item::Model(text) => {
                            card(ui, pink, |ui| _ = ui.label(text));
                        }
                        Item::Error(text) => _ = ui.colored_label(ERROR, text),
                        Item::Command { call, state, output } => {
                            let changes = if call.program == "settings" && *state == State::Asking { self.session.setting_changes(call) } else { vec![] };
                            ui.push_id(i, |ui| decision = decision.or(command_card(ui, call, *state, output, &changes, self.session.running.is_none(), page_height)));
                        }
                    }
                }
                if !assistant.draft.trim().is_empty() {
                    card(ui, pink, |ui| _ = ui.label(assistant.draft.trim()));
                }
                if assistant.thinking() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.colored_label(MUTED, "Thinking...");
                    });
                }
            });
            match decision {
                Some(true) => self.session.approve(),
                Some(false) => self.session.assistant.refuse(),
                None => {}
            }
        });
    }

    /// The conversations, the open one marked.
    fn talks(&mut self, ui: &mut Ui) {
        let free = !self.session.assistant.changing();
        let new = filled_button("➕", "New conversation", rgb(settings::PINK)).min_size(Vec2::new(ui.available_width(), 36.0));
        if ui.add_enabled(free, new).clicked() {
            // An empty one is new already.
            if !self.session.assistant.items.is_empty() {
                self.session.assistant.clear();
            }
            self.chat.focus = true;
        }
        ui.add_space(4.0);
        let mut open = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 4.0);
            for talk in self.session.assistant.talks.clone() {
                if let Some((id, name)) = &mut self.chat.renaming
                    && *id == talk.id
                {
                    let field = ui.add(egui::TextEdit::singleline(name).id_salt("new name").desired_width(f32::INFINITY));
                    if field.lost_focus() {
                        // Escape keeps the old name, and so does an empty field.
                        if !ui.input(|i| i.key_pressed(egui::Key::Escape)) && !name.trim().is_empty() {
                            let result = self.session.assistant.rename(id, name);
                            self.chat_notice(result);
                        }
                        self.chat.renaming = None;
                    } else {
                        field.request_focus();
                    }
                    continue;
                }
                let active = talk.id == self.session.assistant.id;
                // From the right, so that the name gets the room the buttons leave.
                let right = egui::Layout::right_to_left(Align::Center);
                ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 32.0), right, |ui| {
                    let small = |symbol| egui::Button::new(icon(symbol, MUTED)).frame(false).min_size(Vec2::splat(24.0));
                    let delete = ui.add_enabled(free || !active, small("🗑")).on_hover_text("Delete").clicked();
                    if ui.add(small("✏")).on_hover_text("Rename").clicked() {
                        self.chat.renaming = Some((talk.id.clone(), talk.title.clone()));
                    }
                    let text = RichText::new(&talk.title).color(if active { ACCENT } else { TEXT });
                    let fill = if active { tint(ACCENT, 0.18) } else { Color32::TRANSPARENT };
                    let size = Vec2::new(ui.available_width(), 32.0);
                    let row = egui::Button::new(text).right_text("").fill(fill).stroke(Stroke::NONE).truncate().min_size(size);
                    if ui.add_enabled(free, row).on_hover_text(format!("{}\n{}", talk.title, talk.age())).clicked() && !active {
                        open = Some(talk.id.clone());
                    }
                    if delete {
                        self.chat.deleting = Some(talk);
                    }
                });
            }
        });
        if let Some(id) = open {
            let result = self.session.assistant.open(&id);
            self.chat_notice(result);
        }
    }

    fn chat_notice(&mut self, result: Result<()>) {
        self.session.assistant.notice = result.err().map(|e| format!("{e:#}")).unwrap_or_default();
    }

    /// The question before a conversation is deleted, and a picture in its full size.
    fn talk_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(talk) = &self.chat.deleting {
            let mut answer = None;
            let modal = egui::Modal::new(egui::Id::unique("delete talk")).show(ctx, |ui| {
                ui.set_width(400.0);
                ui.heading("Delete conversation");
                ui.label(format!("\"{}\" is deleted with its pictures. This cannot be undone.", talk.title));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.add(icon_button("✖", WARN, "Cancel")).clicked() {
                        answer = Some(false);
                    }
                    if ui.add(filled_button("🗑", "Delete", ERROR)).clicked() {
                        answer = Some(true);
                    }
                });
            });
            if modal.should_close() {
                answer = answer.or(Some(false));
            }
            if let Some(yes) = answer
                && let Some(talk) = self.chat.deleting.take()
                && yes
            {
                let result = self.session.assistant.remove(&talk.id);
                self.chat_notice(result);
            }
        }
        if let Some(picture) = self.chat.large.clone() {
            let texture = self.chat.thumbs.get(ctx, &picture, 1600);
            let modal = egui::Modal::new(egui::Id::unique("large picture")).show(ctx, |ui| match texture {
                Some(texture) => _ = ui.add(egui::Image::new(&texture).max_size(ctx.content_rect().size() * 0.85)),
                None => _ = ui.spinner(),
            });
            if modal.should_close() || modal.response.clicked() {
                self.chat.large = None;
            }
        }
    }

    /// Pictures from the file dialog, the clipboard, and dropped on the window.
    fn take_pictures(&mut self, ui: &Ui) {
        let mut files = vec![];
        if let Some(dialog) = &self.chat.dialog {
            match dialog.try_recv() {
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.chat.dialog = None,
                Ok(chosen) => files = chosen,
            }
        }
        let (dropped, pasted) = ui.input(|i| {
            let pasted = i.events.iter().filter_map(|e| if let egui::Event::PasteImage(image) = e { Some(image.clone()) } else { None });
            (i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect::<Vec<_>>(), pasted.collect::<Vec<_>>())
        });
        files.extend(dropped);
        for file in files {
            self.session.assistant.attach(move || Picture::load(&file));
        }
        for image in pasted {
            self.session.assistant.attach(move || {
                let rgba = image.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
                Picture::from_pixels("clipboard", image.width() as u32, image.height() as u32, rgba)
            });
        }
    }

    /// Opens the system file dialog on its own thread, so that the window keeps working.
    fn open_picture_dialog(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        self.chat.dialog = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let dialog = rfd::FileDialog::new().set_title("Choose pictures").add_filter("Pictures", &picture::TYPES);
            let _ = tx.send(dialog.pick_files().unwrap_or_default());
            drop(tx);
            ctx.request_repaint();
        });
    }

    /// The field for a request with its pictures and buttons, all in one frame.
    fn composer(&mut self, ui: &mut Ui, pink: Color32) {
        if !self.session.assistant.notice.is_empty() {
            ui.colored_label(ERROR, &self.session.assistant.notice);
        }
        let field = egui::Id::unique("question field");
        let border = if ui.memory(|m| m.has_focus(field)) { pink } else { BORDER };
        let frame = Frame::new().fill(CARD).stroke(Stroke::new(1.0, border)).corner_radius(CornerRadius::same(20));
        frame.inner_margin(Margin { left: 14, right: 8, top: 10, bottom: 8 }).show(ui, |ui| {
            let assistant = &mut self.session.assistant;
            if !assistant.attached.is_empty() || assistant.attaching > 0 {
                let mut remove = None;
                ui.horizontal(|ui| {
                    for (i, picture) in assistant.attached.iter().enumerate() {
                        if self.chat.thumbs.show(ui, picture, Vec2::new(72.0, 44.0)) {
                            self.chat.large = Some(picture.clone());
                        }
                        if ui.add(egui::Button::new(icon("✖", MUTED)).frame(false)).on_hover_text("Remove the picture").clicked() {
                            remove = Some(i);
                        }
                    }
                    if assistant.attaching > 0 {
                        ui.spinner();
                    }
                });
                if let Some(i) = remove {
                    assistant.attached.remove(i);
                }
            }
            let height = (ui.available_height() - 42.0).max(24.0);
            let width = ui.available_width();
            let area = egui::ScrollArea::vertical().id_salt("question text").max_height(height).min_scrolled_height(height);
            let input = area.show(ui, |ui| {
                let enter = egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter);
                let text = egui::TextEdit::multiline(&mut self.chat.question).id(field).return_key(enter).desired_rows(1);
                let text = text.hint_text("Ask, or say what to do").frame(Frame::NONE).desired_width(width - 8.0);
                ui.add(text.min_size(Vec2::new(width - 8.0, height)))
            });
            let input = input.inner;
            if std::mem::take(&mut self.chat.focus) {
                input.request_focus();
            }
            let enter = input.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
            let mut choose = false;
            let mut send = false;
            ui.horizontal(|ui| {
                let plus: [&[(f32, f32)]; 2] = [&[(-6.0, 0.0), (6.0, 0.0)], &[(0.0, -6.0), (0.0, 6.0)]];
                let idle = self.chat.dialog.is_none();
                choose = round_button(ui, idle, BORDER, "Add pictures", |p, center, color| lines(p, center, color, &plus)).clicked();
                ui.label(RichText::new("Shift+Enter: new line   Ctrl+V: picture from the clipboard").size(11.5).color(MUTED));
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let used = RichText::new(self.session.assistant.usage.text()).size(11.5).color(MUTED);
                    let used = |ui: &mut Ui| _ = ui.add(egui::Label::new(used).truncate()).on_hover_text("In this conversation. What comes from the cache of the provider costs less.");
                    if self.session.assistant.busy() {
                        let square = |p: &egui::Painter, center, color| _ = p.rect_filled(egui::Rect::from_center_size(center, Vec2::splat(11.0)), 2.5, color);
                        if round_button(ui, true, ERROR, "Stop", square).clicked() {
                            self.session.assistant.stop();
                        }
                        return used(ui);
                    }
                    let assistant = &self.session.assistant;
                    let ready = assistant.attaching == 0 && (!self.chat.question.trim().is_empty() || !assistant.attached.is_empty());
                    let arrow: [&[(f32, f32)]; 2] = [&[(0.0, 7.0), (0.0, -6.0)], &[(-5.5, -1.0), (0.0, -6.5), (5.5, -1.0)]];
                    let clicked = round_button(ui, ready, pink, "Send", |p, center, color| lines(p, center, color, &arrow)).clicked();
                    send = ready && (clicked || enter);
                    used(ui);
                });
            });
            if send {
                self.session.assistant.send(&std::mem::take(&mut self.chat.question));
                input.request_focus();
            }
            if choose {
                self.open_picture_dialog(ui.ctx());
            }
        });
    }

    fn settings_page(&mut self, ui: &mut Ui) {
        self.session.load_offers();
        let form = match &mut self.form {
            Ok(form) => form,
            Err(e) => {
                let mut retry = false;
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.heading("Cannot read the config");
                    ui.colored_label(ERROR, e.as_str());
                    retry = ui.add(icon_button("🔄", rgb(settings::CYAN), "Try again")).clicked();
                });
                if retry {
                    self.form = self.session.form();
                }
                return;
            }
        };

        let bar = Frame::new().fill(SIDEBAR).inner_margin(Margin::symmetric(18, 12));
        egui::Panel::bottom("save").resizable(false).frame(bar).show(ui, |ui| {
            ui.horizontal(|ui| {
                let dirty = form.dirty();
                if ui.add_enabled(dirty, filled_button("💾", "Save", OK)).clicked() {
                    self.message = Some(self.session.save(form));
                }
                if ui.add_enabled(dirty, icon_button("↩", WARN, "Revert")).clicked() {
                    form.revert();
                    self.message = None;
                }
                if ui.add(icon_button("⟲", rgb(settings::PURPLE), "Load defaults")).clicked() {
                    form.load_defaults();
                    self.message = None;
                }
                match &self.message {
                    Some(Err(e)) => ui.colored_label(ERROR, e),
                    _ if form.dirty() => ui.colored_label(WARN, "Unsaved changes"),
                    Some(Ok(m)) => ui.colored_label(OK, m),
                    None => match self.session.save_path() {
                        Ok(path) => ui.colored_label(MUTED, format!("Saves to {}", tools::short(&path))),
                        Err(e) => ui.colored_label(ERROR, e),
                    },
                }
            });
        });

        let page = Frame::new().fill(BACKGROUND).inner_margin(Margin::symmetric(18, 14));
        egui::Panel::top("groups").resizable(false).show_separator_line(false).frame(page).show(ui, |ui| {
            ui.label(RichText::new("Cluster settings").size(22.0).strong());
            ui.colored_label(
                MUTED,
                "Start parameters are used when a new cluster is deployed. An existing cluster keeps the ones it was created with.",
            );
            ui.horizontal_wrapped(|ui| {
                for (i, group) in GROUPS.iter().enumerate() {
                    let color = rgb(group.color);
                    let active = self.tab == i;
                    let mark = if group.fields.iter().any(|f| form.is_changed(f.key)) { "  •" } else { "" };
                    let text = RichText::new(format!("{}{mark}", group.title));
                    let tab = egui::Button::new(text.color(if active { BACKGROUND } else { MUTED }))
                        .fill(if active { color } else { CARD })
                        .stroke(Stroke::new(1.0, if active { color } else { BORDER }))
                        .corner_radius(CornerRadius::same(15));
                    if ui.add(tab).clicked() {
                        self.tab = i;
                    }
                }
            });
        });
        let mut browse = false;
        egui::CentralPanel::default().frame(page).show(ui, |ui| {
            let group = &GROUPS[self.tab];
            let color = rgb(group.color);
            // Its own id, so every tab keeps its own scroll position.
            egui::ScrollArea::vertical().id_salt(group.title).auto_shrink(false).show(ui, |ui| {
                card(ui, color, |ui| {
                    ui.spacing_mut().item_spacing.y = 12.0;
                    ui.label(RichText::new(group.title).color(color).strong().size(17.0));
                    let fields: Vec<_> = group.fields.iter().collect();
                    let has_model = fields.iter().any(|f| f.kind == Kind::Model);
                    if has_model {
                        self.session.offer_models(form);
                    }
                    let models = self.session.models(form).and_then(|m| m.as_ref().ok()).map_or(&[][..], Vec::as_slice);
                    browse = setting_fields(ui, &fields, form, color, &self.session.status, self.session.offers.as_ref(), models);
                    if has_model {
                        models_line(ui, form, &mut self.session);
                    }
                    if group.fields.iter().any(|f| matches!(f.kind, Kind::Addons | Kind::StorageClasses) || f.key == "longhorn") {
                        ui.colored_label(MUTED, "To bring changes into a running cluster, save and press the button for them on the Cluster page.");
                    }
                });
            });
        });
        if browse && self.iso_dialog.is_none() {
            self.open_iso_dialog(ui.ctx());
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some((action, question)) = &self.confirm else { return };
        let action = action.clone();
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("confirm")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.heading(action.title());
            ui.label(question);
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.add(icon_button("✖", WARN, "Cancel")).clicked() {
                    answer = Some(false);
                }
                if ui.add(filled_button(action.icon().symbol, action.title(), ERROR)).clicked() {
                    answer = Some(true);
                }
            });
        });
        if modal.should_close() {
            answer = answer.or(Some(false));
        }
        if let Some(yes) = answer {
            self.confirm = None;
            if yes {
                self.session.start(action);
            }
        }
    }
}

/// Returns true when Delete is pressed.
/// A command of the assistant. Returns the decision of the user when it is made.
fn command_card(ui: &mut Ui, call: &Call, state: State, output: &str, changes: &[String], idle: bool, page_height: f32) -> Option<bool> {
    let (color, word) = match state {
        State::Waiting => (MUTED, "waiting"),
        State::Asking if call.is_dangerous() => (ERROR, "deletes or replaces something: run it?"),
        State::Asking => (WARN, "run it?"),
        State::Running => (ACCENT, "running"),
        State::Done => (OK, "done"),
        State::Failed => (ERROR, "failed"),
        State::Refused => (MUTED, "not run"),
    };
    let mut decision = None;
    card(ui, color, |ui| {
        ui.horizontal_wrapped(|ui| {
            if state == State::Running {
                ui.spinner();
            }
            ui.colored_label(color, word);
            ui.colored_label(MUTED, &call.why);
        });
        ui.add(egui::Label::new(RichText::new(call.line()).monospace()).wrap());
        changes.iter().for_each(|c| _ = ui.label(c));
        if !call.input.is_empty() {
            // It is drawn closed while the command waits, and egui remembers that: another id opens it for the question.
            let asking = state == State::Asking;
            egui::CollapsingHeader::new("Input").id_salt(("input", asking)).default_open(asking).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(&call.input).monospace()).wrap());
            });
        }
        if state == State::Asking {
            ui.horizontal(|ui| {
                if ui.add_enabled(idle, filled_button("▶", "Run", color)).clicked() {
                    decision = Some(true);
                }
                if ui.add(icon_button("✖", MUTED, "Do not run")).clicked() {
                    decision = Some(false);
                }
                if !idle {
                    ui.colored_label(MUTED, "Another action is running");
                }
            });
        }
        if !output.is_empty() {
            let open = matches!(state, State::Running | State::Failed);
            // Another id for each state, or it would stay open after the command is done.
            egui::CollapsingHeader::new("Output").id_salt(open).default_open(open).show(ui, |ui| {
                // Grows with the text up to a part of the page, more while there is something to follow. Without the
                // minimum it would take only what is left below it on the page, which is a few lines.
                let height = (page_height * if state == State::Running { 0.7 } else { 0.5 }).max(160.0);
                let area = egui::ScrollArea::both().max_height(height).min_scrolled_height(height);
                area.auto_shrink([false, true]).stick_to_bottom(true).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(output).monospace()).extend());
                });
            });
        }
    });
    decision
}

fn node_card(ui: &mut Ui, node: &Node, idle: bool) -> bool {
    let color = match node.state() {
        "Ready" if node.problems.is_empty() => rgb(settings::BLUE),
        "Ready" => WARN,
        "NOT READY" => ERROR,
        _ => MUTED,
    };
    let mut delete = false;
    card(ui, color, |ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(&node.name).color(color).strong().size(16.0));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if node.primary {
                    ui.colored_label(MUTED, "primary").on_hover_text("Goes away only with the whole cluster");
                } else {
                    delete = ui.add_enabled(idle, filled_button("🗑", "Delete", ERROR)).clicked();
                }
            });
        });
        ui.spacing_mut().interact_size.y = 18.0;
        ui.label(format!("{}, {}, {}", node.state(), node.role(), node.ip));
        if !node.problems.is_empty() {
            ui.colored_label(WARN, node.problems.join(", "));
        }
        for (label, value, share) in node.meters() {
            meter(ui, label, &value, Some(share), color);
        }
        if node.cpu.is_none() && node.ready {
            ui.colored_label(MUTED, "CPU and memory use appear once metrics-server has data");
        }
        meter(ui, "Requested by pods", &node.requests(), None, color);
        for (label, value) in &node.facts {
            meter(ui, label, value, None, color);
        }
    });
    delete
}

fn meter(ui: &mut Ui, name: &str, value: &str, usage: Option<f32>, color: Color32) {
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(MUTED, name);
        ui.label(value);
    });
    if let Some(usage) = usage {
        let fill = if usage > 0.9 { ERROR } else if usage > 0.75 { WARN } else { color };
        ui.add(egui::ProgressBar::new(usage).desired_height(7.0).fill(fill));
    }
}

fn section_card(ui: &mut Ui, section: &Section) {
    let color = rgb(section.color);
    card(ui, color, |ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.spacing_mut().interact_size.y = 18.0;
        ui.label(RichText::new(section.title).color(color).strong().size(15.0));
        for row in &section.rows {
            meter(ui, &row.name, &row.value, row.usage, color);
        }
    });
}

/// Returns the text when the button is pressed.
fn text_and_button(ui: &mut Ui, text: &mut String, hint: &str, button: (&str, Color32, &str), enabled: bool) -> Option<String> {
    ui.horizontal(|ui| {
        let edit = egui::TextEdit::singleline(text).hint_text(hint).margin(Margin::symmetric(10, 7));
        ui.add(edit.desired_width(ui.available_width() - 106.0));
        let value = text.trim().to_string();
        let clicked = ui.add_enabled(enabled && !value.is_empty(), icon_button(button.0, button.1, button.2)).clicked();
        clicked.then_some(value)
    })
    .inner
}

/// A tickable image. One that is in use cannot be ticked.
fn image_row(ui: &mut Ui, picked: &mut HashSet<String>, key: &str, name: &str, size: &str, used: Option<bool>) {
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.spacing_mut().interact_size.y = 22.0;
    ui.horizontal(|ui| {
        let locked = used == Some(true);
        let mut on = !locked && picked.contains(key);
        // Digests are long: keep room for the size and the state.
        let width = ui.available_width() - 170.0;
        ui.allocate_ui_with_layout(Vec2::new(width, 24.0), egui::Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(width);
            if ui.add_enabled(!locked, egui::Checkbox::without_text(&mut on)).changed() {
                if on { picked.insert(key.to_string()) } else { picked.remove(key) };
            }
            ui.add(egui::Label::new(name).truncate()).on_hover_text(name);
        });
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            match used {
                Some(true) => _ = ui.colored_label(OK, "used"),
                Some(false) => _ = ui.colored_label(WARN, "unused"),
                None => {}
            }
            ui.colored_label(MUTED, size);
        });
    });
}

/// Controls for the fields, the large ones first. Returns true when the button to choose a file is
/// pressed.
fn setting_fields(
    ui: &mut Ui,
    fields: &[&Field],
    form: &mut Form,
    color: Color32,
    status: &Option<Result<Status, String>>,
    offers: Option<&Offers>,
    models: &[Model],
) -> bool {
    let is_wide = |f: &&&Field| matches!(f.kind, Kind::Addons | Kind::InstallDir | Kind::StorageClasses);
    let (wide, narrow): (Vec<&Field>, Vec<&Field>) = fields.iter().partition(is_wide);
    let addons = form.values["addons"].clone();
    for field in wide {
        let changed = form.is_changed(field.key);
        let value = form.values.get_mut(field.key).expect("every field has a value");
        match field.kind {
            Kind::InstallDir => dir_picker(ui, field, value, changed, color),
            Kind::StorageClasses => class_editor(ui, value, &addons, color),
            _ => addon_picker(ui, field, value, changed, color, status),
        }
    }
    let iso = form.values["iso_url"].clone();
    let provider = form.values["ai_provider"].clone();
    let mut browse = false;
    for pair in narrow.chunks(2) {
        ui.columns(2, |cols| {
            for (col, field) in cols.iter_mut().zip(pair) {
                let changed = form.is_changed(field.key);
                let value = form.values.get_mut(field.key).expect("every field has a value");
                browse |= input(col, field, value, changed, color, offers, models);
            }
        });
        if pair.iter().any(|f| f.key == "github_token")
            && let Some((text, used_up)) = github::limit_note()
        {
            ui.colored_label(if used_up { WARN } else { MUTED }, text);
        }
        // Under both fields, as they choose the image together.
        if let Some(field) = pair.iter().find(|f| ["vm_image", "kubernetes_version"].contains(&f.key)) {
            match offers {
                Some(offers) => {
                    if let Some(note) = offers.note(field.key, &form.values) {
                        ui.colored_label(if note.warning { WARN } else if field.key == "vm_image" { OK } else { MUTED }, note.text);
                    }
                }
                None => {
                    ui.colored_label(MUTED, "Asking minikube and GitHub...");
                }
            }
        }
    }
    if form.values["iso_url"] != iso {
        form.set_iso(form.values["iso_url"].clone());
    }
    // A model of one provider means nothing to another.
    if form.values["ai_provider"] != provider {
        form.values.insert("ai_model", String::new());
    }
    browse
}

fn addon_picker(
    ui: &mut Ui,
    field: &Field,
    value: &mut String,
    changed: bool,
    color: Color32,
    status: &Option<Result<Status, String>>,
) {
    let known = match status {
        Some(Ok(Status { addons: Some(Ok(known)), .. })) => known,
        Some(Ok(Status { addons: Some(Err(e)), .. })) | Some(Err(e)) => {
            ui.colored_label(ERROR, format!("Cannot list addons: {e}"));
            return;
        }
        _ => {
            ui.spinner();
            return;
        }
    };
    let mark = if changed { "  •" } else { "" };
    ui.label(RichText::new(format!("{}{mark}", field.label)).color(if changed { color } else { MUTED }));
    // Selected earlier but no longer offered: still shown, so it can be unticked.
    let mut all: BTreeMap<&str, bool> = known.iter().map(|(name, on)| (name.as_str(), *on)).collect();
    let selected = value.clone();
    for name in selected.lines().filter(|l| !l.is_empty()) {
        all.entry(name).or_insert(false);
    }
    let all: Vec<_> = all.into_iter().collect();
    let rows = all.len().div_ceil(3);
    ui.columns(3, |cols| {
        for (col, part) in cols.iter_mut().zip(all.chunks(rows.max(1))) {
            col.spacing_mut().item_spacing.y = 2.0;
            for (name, enabled) in part {
                let mut on = selected.lines().any(|l| l == *name);
                let text = if *enabled { RichText::new(format!("{name}  (enabled)")).color(OK) } else { RichText::new(*name) };
                let mut row = col.checkbox(&mut on, text);
                if let Some(hint) = addon_hint(name) {
                    row = row.on_hover_text(hint);
                }
                if row.changed() {
                    toggle_item(value, name);
                }
            }
        }
    });
    ui.colored_label(MUTED, "Point at an addon to see what it does. \"(enabled)\" is the state in the cluster now.");
}

/// One setting: its label, with a dot if changed, and the control for its kind. Returns true when
/// the button to choose a file is pressed.
fn input(
    ui: &mut Ui,
    field: &Field,
    value: &mut String,
    changed: bool,
    color: Color32,
    offers: Option<&Offers>,
    models: &[Model],
) -> bool {
    ui.spacing_mut().item_spacing.y = 5.0;
    let label = if changed {
        RichText::new(format!("{}  •", field.label)).color(color)
    } else {
        RichText::new(field.label).color(MUTED)
    };
    if let Kind::Switch(_) = field.kind {
        ui.horizontal(|ui| {
            let mut on = value == "true";
            toggle(ui, &mut on, field.label, color);
            *value = on.to_string();
            ui.label(label);
        });
        return false;
    }
    let label = ui.label(label);
    let hint = RichText::new(field.hint).color(Color32::from_rgb(100, 112, 134));
    let width = ui.available_width();
    let mut browse = false;
    match field.kind {
        Kind::Iso => {
            ui.horizontal(|ui| {
                let text = egui::TextEdit::singleline(value).hint_text(hint).margin(Margin::symmetric(10, 7));
                ui.add(text.desired_width(width - 122.0)).labelled_by(label.id);
                browse = ui.add(icon_button("📂", rgb(settings::YELLOW), "Open file")).on_hover_text("Choose a local ISO image").clicked();
            });
        }
        Kind::Choice(options) => choice(ui, field, value, options, width),
        Kind::KubernetesVersion => {
            let versions: Vec<&str> = offers.iter().flat_map(|o| o.kubernetes.iter().flatten()).map(String::as_str).collect();
            choice(ui, field, value, &versions, width);
        }
        Kind::Suggest(options) => {
            ui.horizontal(|ui| {
                let text = egui::TextEdit::singleline(value).hint_text(hint).margin(Margin::symmetric(10, 7));
                ui.add(text.desired_width(width - 150.0)).labelled_by(label.id);
                choice(ui, field, value, options, 110.0);
            });
        }
        Kind::Model => {
            ui.horizontal(|ui| {
                let text = egui::TextEdit::singleline(value).hint_text(hint).margin(Margin::symmetric(10, 7));
                ui.add(text.desired_width(width - 150.0)).labelled_by(label.id);
                let list = egui::ComboBox::from_id_salt(field.key).width(110.0).height(320.0).selected_text("Choose");
                ui.add_enabled_ui(!models.is_empty(), |ui| {
                    list.show_ui(ui, |ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        for model in models {
                            ui.selectable_value(value, model.id.clone(), model.line());
                        }
                    });
                });
            });
        }
        Kind::List => {
            let rows = value.lines().count().clamp(2, 8);
            let text = egui::TextEdit::multiline(value).hint_text(hint).margin(Margin::symmetric(10, 7));
            ui.add(text.desired_rows(rows).desired_width(width)).labelled_by(label.id).on_hover_text("One item per line");
        }
        _ => {
            let text = egui::TextEdit::singleline(value).hint_text(hint).margin(Margin::symmetric(10, 7));
            let text = text.password(field.kind == Kind::Secret);
            ui.add(text.desired_width(width)).labelled_by(label.id);
        }
    }
    browse
}

/// Where the list of models comes from, and what went wrong with it.
fn models_line(ui: &mut Ui, form: &Form, session: &mut Session) {
    let loading = session.models_loading(form);
    let chosen = &form.values["ai_model"];
    let (color, text) = match session.models(form) {
        _ if loading => (MUTED, "Asking which models there are...".into()),
        None => (MUTED, "Read the list to choose from the models of this provider".into()),
        Some(Err(e)) => (ERROR, format!("Cannot list the models, type a name instead: {e}")),
        Some(Ok(models)) if !chosen.is_empty() && !models.iter().any(|m| m.id == *chosen) => {
            (WARN, format!("The provider does not list {chosen}. It may still know it"))
        }
        Some(Ok(models)) => (MUTED, format!("{} models to choose from", models.iter().filter(|m| !m.id.is_empty()).count())),
    };
    ui.horizontal(|ui| {
        if ui.add_enabled(!loading, icon_button("🔄", rgb(settings::CYAN), "Read the list")).clicked() {
            session.load_models(form);
        }
        ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
    });
}

/// Storage classes with a checkbox each; a click on the triangle opens the fields of a class.
fn class_editor(ui: &mut Ui, value: &mut String, addons: &str, color: Color32) {
    let mut classes = storage::from_form(value);
    let before = classes.clone();
    let addons: Vec<&str> = addons.lines().collect();
    let mut remove = None;
    for (i, class) in classes.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            let state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), ui.scope_id().with("open"), false);
            state
                .show_header(ui, |ui| {
                    ui.checkbox(&mut class.enabled, RichText::new(&class.name).strong());
                    ui.colored_label(MUTED, &class.provisioner);
                    if class.default {
                        ui.colored_label(color, "default");
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(icon_button("🗑", ERROR, "Remove")).clicked() {
                            remove = Some(i);
                        }
                    });
                })
                .body(|ui| class_fields(ui, class, color));
            if let Some(warning) = class.warning(&addons) {
                ui.colored_label(WARN, warning);
            }
        });
    }
    if let Some(i) = remove {
        classes.remove(i);
    }
    ui.menu_button((icon("➕", OK), "Add from a template"), |ui| {
        for (i, title) in storage::TEMPLATES.iter().enumerate() {
            if ui.add(icon_button("🗄", rgb(settings::PINK), title)).clicked() {
                storage::add(&mut classes, i);
                ui.close();
            }
        }
    });
    ui.colored_label(MUTED, "Open a class with the triangle to edit it.");
    ui.colored_label(MUTED, "Applying also deletes classes mkctl added before that are not ticked. Existing volumes stay.");
    if classes != before {
        *value = storage::to_form(&classes);
    }
}

fn class_fields(ui: &mut Ui, class: &mut StorageClass, color: Color32) {
    for pair in storage::FIELDS.chunks(2) {
        ui.columns(2, |cols| {
            for (col, field) in cols.iter_mut().zip(pair) {
                let mut text = class.get(field.key);
                input(col, field, &mut text, false, color, None, &[]);
                class.set(field.key, &text);
            }
        });
    }
}

/// A folder to type or pick from the ones searched for commands, listed in search order.
fn dir_picker(ui: &mut Ui, field: &Field, value: &mut String, changed: bool, color: Color32) {
    input(ui, field, value, changed, color, None, &[]);
    let dirs = tools::search_dirs();
    for warning in tools::dir_warnings(&dirs, value) {
        ui.colored_label(WARN, warning);
    }
    ui.add_space(6.0);
    ui.label("Folders searched for commands, in order. If several have the same command, the top one is used.");
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let chosen = tools::expand(value);
        for (i, dir) in dirs.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.radio(dir.path == chosen, format!("{}.  {}", i + 1, tools::short(&dir.path))).clicked() {
                    *value = tools::short(&dir.path);
                }
                ui.colored_label(if dir.tools.is_empty() { MUTED } else { OK }, dir.note());
            });
        }
    });
    ui.colored_label(MUTED, "This is PATH as mkctl got it. Started from a menu, it can differ from the one in a terminal.");
}

/// Installed copies of a program and the version to install. Returns true to install it.
fn tool_card(ui: &mut Ui, info: &ToolInfo, version: &mut String, color: Color32, idle: bool) -> bool {
    let mut install = false;
    card(ui, color, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(info.tool.name()).color(color).strong().size(15.0));
            ui.colored_label(MUTED, info.tool.about());
        });
        if info.copies.is_empty() {
            ui.colored_label(if info.tool.needed() { WARN } else { MUTED }, "Not installed");
        }
        for (i, (path, version)) in info.copies.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(version).strong());
                ui.colored_label(MUTED, tools::short(path));
                if i == 0 {
                    ui.colored_label(OK, "in use");
                }
            });
        }
        ui.horizontal(|ui| {
            let newest = info.available.iter().flatten().next().map_or("latest".into(), |v| format!("latest, {v}"));
            let text = egui::TextEdit::singleline(version).hint_text(newest).margin(Margin::symmetric(10, 7));
            ui.add(text.desired_width(150.0)).on_hover_text("Type a version, or its beginning to shorten the list");
            egui::ComboBox::from_id_salt(info.tool.name()).width(130.0).height(320.0).selected_text("Versions").show_ui(
                ui,
                |ui| {
                    for v in info.matching(version) {
                        let own = info.version() == Some(v);
                        let label = if own { format!("{v}  (installed)") } else { v.to_string() };
                        if ui.selectable_label(version == v, label).clicked() {
                            *version = v.to_string();
                        }
                    }
                },
            );
            install = ui.add_enabled(idle, filled_button("⬇", "Install", color)).clicked();
        });
        if let Err(e) = &info.available {
            ui.colored_label(WARN, format!("Cannot list versions, type one instead: {e}"));
        }
        let chosen = if version.is_empty() { info.available.iter().flatten().next() } else { Some(&*version) };
        if let Some(warning) = chosen.and_then(|v| info.warning(v)) {
            ui.colored_label(WARN, warning);
        }
    });
    install
}

fn choice(ui: &mut Ui, field: &Field, value: &mut String, options: &[&str], width: f32) {
    let name = |o: &str| if o.is_empty() { "auto".to_string() } else { o.to_string() };
    egui::ComboBox::from_id_salt(field.key).width(width).height(320.0).selected_text(name(value)).show_ui(ui, |ui| {
        for option in options {
            ui.selectable_value(value, option.to_string(), name(option));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A symbol the fonts do not have is shown as an empty box.
    #[test]
    fn the_fonts_have_every_icon() {
        let source = include_str!("gui.rs").split("#[cfg(test)]").next().unwrap();
        let quoted = source.split('"').filter(|s| s.chars().count() == 1 && !s.is_ascii());
        let symbols: Vec<_> = quoted.chain(MENU.iter().flat_map(|m| m.2).map(|a| a.icon().symbol)).collect();
        assert!(symbols.len() > 25);
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let font = egui::FontId::proportional(15.0);
            for symbol in &symbols {
                assert!(ui.fonts_mut(|f| f.has_glyphs(&font, symbol)), "no {symbol} in the fonts");
            }
        });
        output.textures_delta.clear();
    }
}
