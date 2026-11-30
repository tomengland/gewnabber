mod animation;
mod fetch;

use animation::Animation;
use eframe::egui::{self, TextureHandle, Ui};
use fetch::Preview;
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, mpsc},
    time::Instant,
};
use url::Url;

const CACHE_LIMIT: usize = 8 * 1024 * 1024;
const MAX_ENTRIES: usize = 128;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Mode {
    #[default]
    Automatic,
    Click,
    Off,
}
impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Automatic => "Automatic",
            Self::Click => "Click to load",
            Self::Off => "Off",
        }
    }
    fn read(key: &str) -> Self {
        let saved = crate::preference_file(key).and_then(|p| std::fs::read_to_string(p).ok());
        [Self::Click, Self::Off]
            .into_iter()
            .find(|m| Some(m.label()) == saved.as_deref())
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum PreviewSize {
    Compact,
    #[default]
    Standard,
    Large,
}
impl PreviewSize {
    fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Standard => "Standard",
            Self::Large => "Large",
        }
    }
    fn dimensions(self, available: egui::Vec2) -> egui::Vec2 {
        let (fraction, limit, height_fraction) = match self {
            Self::Compact => (0.55, 520., 0.35),
            Self::Standard => (0.82, 840., 0.55),
            Self::Large => (1.0, 1200., 0.72),
        };
        egui::vec2(
            (available.x * fraction)
                .max(260.)
                .min(available.x)
                .min(limit),
            (available.y * height_fraction).max(1.),
        )
    }
}

enum Content {
    Card(String, String),
    Gif(Arc<[u8]>, TextureHandle),
    GifLink,
    Evicted,
    Unavailable,
}
impl Content {
    fn bytes(&self) -> usize {
        match self {
            Self::Gif(raw, thumb) => raw.len() + 2 * thumb.byte_size(),
            Self::Card(t, d) => t.len() + d.len(),
            _ => 0,
        }
    }
}
struct Cached {
    content: Content,
    last_seen: u64,
    gif: bool,
}
struct Flight {
    discard: bool,
    key: String,
    gif: bool,
    result: mpsc::Receiver<Option<Preview>>,
}
struct Player {
    key: String,
    animation: Animation,
    texture: TextureHandle,
    due: Instant,
    frames: usize,
    finished: bool,
}

#[derive(Default)]
pub struct Media {
    #[cfg(test)]
    fixture: Option<fn(&str, bool) -> Option<Preview>>,
    gifs: Mode,
    cards: Mode,
    size: PreviewSize,
    cache: HashMap<String, Cached>,
    flight: Option<Flight>,
    player: Option<Player>,
    wanted: Option<String>,
    clicked: Option<String>,
    next_fetch: Option<Instant>,
    frame: u64,
    active: bool,
    room: String,
}
impl Media {
    pub fn saved() -> Self {
        Self {
            size: crate::preference_file("preview-size")
                .and_then(|p| std::fs::read_to_string(p).ok())
                .and_then(|v| {
                    [PreviewSize::Compact, PreviewSize::Large]
                        .into_iter()
                        .find(|s| s.label() == v.trim())
                })
                .unwrap_or_default(),
            gifs: Mode::read("gif-previews"),
            cards: Mode::read("link-previews"),
            ..Self::default()
        }
    }
    pub fn settings(&mut self, ui: &mut Ui, notice: &mut String) {
        ui.strong("Inline previews");
        for (label, key, mode) in [
            ("GIFs", "gif-previews", &mut self.gifs),
            ("Link cards", "link-previews", &mut self.cards),
        ] {
            let previous = *mode;
            egui::ComboBox::from_label(label)
                .selected_text(mode.label())
                .show_ui(ui, |ui| {
                    for choice in [Mode::Automatic, Mode::Click, Mode::Off] {
                        ui.selectable_value(mode, choice, choice.label());
                    }
                });
            if *mode != previous {
                if crate::save_preference(key, mode.label()).is_none() {
                    *notice = "Could not save preview settings.".into();
                }
                if let Some(flight) = &mut self.flight {
                    flight.discard = true;
                }
                self.cache.clear();
                self.player = None;
                self.clicked = None;
            }
        }
        let previous = self.size;
        egui::ComboBox::from_label("Preview size")
            .selected_text(self.size.label())
            .show_ui(ui, |ui| {
                for size in [
                    PreviewSize::Compact,
                    PreviewSize::Standard,
                    PreviewSize::Large,
                ] {
                    ui.selectable_value(&mut self.size, size, size.label());
                }
            });
        if self.size != previous
            && crate::save_preference("preview-size", self.size.label()).is_none()
        {
            *notice = "Could not save preview size.".into();
        }
        ui.weak("Loading a preview contacts the linked site and shares your IP address.");
    }
    pub fn clear(&mut self) {
        if let Some(flight) = &mut self.flight {
            flight.discard = true;
        }
        self.cache.clear();
        self.player = None;
        self.clicked = None;
    }
    pub fn begin(&mut self, ctx: &egui::Context, room: Option<&str>) {
        self.frame = self.frame.wrapping_add(1);
        self.active =
            room.is_some() && ctx.input(|i| i.focused && i.viewport().minimized != Some(true));
        self.wanted = None;
        if room.unwrap_or("") != self.room {
            self.room = room.unwrap_or("").to_owned();
            self.clicked = None;
            self.player = None;
        }
        if !self.active {
            self.player = None;
        }
        let Some(flight) = self.flight.as_ref() else {
            return;
        };
        let result = match flight.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        let flight = self.flight.take().unwrap();
        let mode = if flight.gif { self.gifs } else { self.cards };
        if flight.discard || mode == Mode::Off {
            return;
        }
        let content = match result {
            Some(Preview::Card(t, d)) => Content::Card(t, d),
            Some(Preview::Gif(data, image)) => Content::Gif(
                data,
                ctx.load_texture("GIF preview", image, egui::TextureOptions::LINEAR),
            ),
            Some(Preview::GifLink) => Content::GifLink,
            None => Content::Unavailable,
        };
        let gif = flight.gif || matches!(content, Content::GifLink);
        self.cache.insert(
            flight.key,
            Cached {
                content,
                gif,
                last_seen: self.frame,
            },
        );
        self.trim();
    }
    fn trim(&mut self) {
        while self.cache.len() > MAX_ENTRIES {
            let key = self
                .cache
                .iter()
                .min_by_key(|(_, c)| c.last_seen)
                .unwrap()
                .0
                .clone();
            self.cache.remove(&key);
        }
        let mut used: usize = self.cache.values().map(|c| c.content.bytes()).sum();
        while used > CACHE_LIMIT {
            let Some((_, c)) = self
                .cache
                .iter_mut()
                .filter(|(_, c)| c.content.bytes() > 0)
                .min_by_key(|(_, c)| c.last_seen)
            else {
                break;
            };
            used -= c.content.bytes();
            c.content = Content::Evicted;
        }
    }
    fn request(&mut self, url: &str, gif: bool, ctx: &egui::Context) {
        if self.flight.is_some() || !self.active {
            return;
        }
        let (tx, result) = mpsc::channel();
        let key = url.to_owned();
        let link = key.clone();
        let ctx = ctx.clone();
        let loader = fetch::load;
        #[cfg(test)]
        let loader = self.fixture.unwrap_or(loader);
        if std::thread::Builder::new()
            .name("inline-preview".into())
            .spawn(move || {
                let _ = tx.send(loader(&link, gif));
                ctx.request_repaint();
            })
            .is_ok()
        {
            self.flight = Some(Flight {
                key,
                gif,
                result,
                discard: false,
            });
        }
    }
    pub fn line(&mut self, ui: &mut Ui, body: &str) {
        static LINKS: LazyLock<linkify::LinkFinder> = LazyLock::new(|| {
            let mut finder = linkify::LinkFinder::new();
            finder.kinds(&[linkify::LinkKind::Url]);
            finder
        });
        for link in LINKS.links(body).take(4) {
            let Ok(url) = Url::parse(link.as_str()) else {
                continue;
            };
            if !matches!(url.scheme(), "https" | "http") {
                continue;
            }
            let key = url.as_str();
            let gif = self.cache.get(key).map_or_else(
                || url.path().to_ascii_lowercase().ends_with(".gif"),
                |c| c.gif,
            );
            let mode = if gif { self.gifs } else { self.cards };
            let domain = url.host_str().unwrap_or("Open link");
            let available = self
                .cache
                .get(key)
                .is_some_and(|c| matches!(c.content, Content::Gif(..) | Content::Card(..)));
            let compact = self
                .cache
                .get(key)
                .is_some_and(|c| matches!(c.content, Content::Evicted | Content::Unavailable));
            let expanded = !compact && mode != Mode::Off && (available || mode == Mode::Automatic);
            let bounds = self
                .size
                .dimensions(egui::vec2(ui.available_width(), ui.clip_rect().height()));
            let pad = if expanded { 8 } else { 0 };
            let width = (bounds.x - 2. * f32::from(pad)).max(1.);
            let mut load = false;
            let mut play = false;
            let tile = egui::Frame::new()
                .fill(if expanded {
                    ui.visuals().faint_bg_color
                } else {
                    egui::Color32::TRANSPARENT
                })
                .corner_radius(6)
                .inner_margin(pad)
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.horizontal_wrapped(|ui| {
                        ui.hyperlink_to(domain, key).on_hover_text(key);
                        if mode == Mode::Off {
                            return;
                        }
                        let content = self.cache.get(key).map(|c| &c.content);
                        if matches!(content, Some(Content::Evicted))
                            || (mode == Mode::Click && !available)
                        {
                            if ui
                                .small_button(if gif { "Load GIF" } else { "Load preview" })
                                .clicked()
                            {
                                self.clicked = Some(key.into());
                            }
                            load = self.clicked.as_deref() == Some(key);
                        } else if matches!(content, None | Some(Content::GifLink)) {
                            load = true;
                        } else if matches!(content, Some(Content::Unavailable)) {
                            ui.weak("Preview unavailable");
                            if ui.small_button("Retry").clicked() {
                                self.clicked = Some(key.into());
                            }
                            load = self.clicked.as_deref() == Some(key);
                        }
                    });
                    if mode == Mode::Off {
                        return;
                    }
                    if let Some(c) = self.cache.get_mut(key) {
                        match &c.content {
                            Content::Card(title, desc) => {
                                let font = match self.size {
                                    PreviewSize::Compact => 14.,
                                    PreviewSize::Standard => 16.,
                                    PreviewSize::Large => 18.,
                                };
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(title).size(font + 2.).strong(),
                                    )
                                    .wrap(),
                                );
                                if !desc.is_empty() {
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(desc).size(font))
                                            .wrap(),
                                    );
                                }
                            }
                            Content::Gif(_, poster) => {
                                let current = self
                                    .player
                                    .as_ref()
                                    .filter(|p| p.key == key)
                                    .map_or(poster, |p| &p.texture);
                                let size = current.size_vec2();
                                let scale = (width / size.x).min(bounds.y / size.y).min(2.);
                                let image = ui.add(
                                    egui::Image::new((current.id(), size * scale))
                                        .sense(egui::Sense::click()),
                                );
                                play = image.clicked();
                                if ui.is_rect_visible(image.rect)
                                    && (self.wanted.is_none()
                                        || self.player.as_ref().is_some_and(|p| p.key == key)
                                        || play)
                                {
                                    self.wanted = Some(key.into());
                                }
                            }
                            _ => {}
                        }
                    }
                });
            if !ui.is_rect_visible(tile.response.rect) {
                continue;
            }
            if let Some(c) = self.cache.get_mut(key) {
                c.last_seen = self.frame;
            }
            if load && self.active && self.flight.is_none() {
                if let Some(wait) = self
                    .next_fetch
                    .and_then(|next| next.checked_duration_since(Instant::now()))
                {
                    ui.ctx().request_repaint_after(wait);
                    continue;
                }
                self.next_fetch = Some(Instant::now() + std::time::Duration::from_millis(200));
                self.request(key, gif, ui.ctx());
                if self.clicked.as_deref() == Some(key) {
                    self.clicked = None;
                }
            }
            if play {
                self.player = None;
            }
        }
    }
    pub fn finish(&mut self, ctx: &egui::Context) {
        let Some(key) = self.wanted.take().filter(|_| self.active) else {
            self.player = None;
            return;
        };
        let Some(Cached {
            content: Content::Gif(data, _),
            ..
        }) = self.cache.get(&key)
        else {
            self.player = None;
            return;
        };
        let now = Instant::now();
        if self.player.as_ref().is_none_or(|p| p.key != key) {
            let Some(mut animation) = Animation::new(data.clone()) else {
                return;
            };
            let Some((image, delay)) = animation.frame() else {
                return;
            };
            self.player = Some(Player {
                key,
                animation,
                texture: ctx.load_texture("Playing GIF", image, egui::TextureOptions::LINEAR),
                due: now + delay,
                frames: 1,
                finished: false,
            });
        }
        let player = self.player.as_mut().unwrap();
        if player.finished {
            return;
        }
        if now >= player.due {
            let mut next = player.animation.frame();
            if next.is_none() && player.frames > 1 {
                if let Some(animation) = Animation::new(data.clone()) {
                    player.animation = animation;
                    player.frames = 0;
                    next = player.animation.frame();
                }
            }
            if let Some((image, delay)) = next {
                // All frames use the GIF canvas dimensions. Update the existing
                // GPU allocation instead of redefining it on every frame.
                player
                    .texture
                    .set_partial([0, 0], image, egui::TextureOptions::LINEAR);
                player.due = now + delay;
                player.frames += 1;
            } else {
                player.finished = true;
                return;
            }
        }
        ctx.request_repaint_after(player.due.saturating_duration_since(now));
    }
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod profile;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendered_previews_fit_the_chat_pane_and_resize() {
        fn layout(width: f32, height: f32, size: PreviewSize) -> (egui::Vec2, usize) {
            let ctx = egui::Context::default();
            let poster = ctx.load_texture(
                "fixture",
                egui::ColorImage::filled([640, 320], egui::Color32::WHITE),
                Default::default(),
            );
            let id = poster.id();
            let mut media = Media {
                size,
                ..Default::default()
            };
            let description = "The fleet route includes the inner planets and two outer observation points. Review each waypoint before departure.";
            for (url, gif, content) in [
                (
                    "https://example.org/orbit.gif",
                    true,
                    Content::Gif(Arc::from([]), poster),
                ),
                (
                    "https://example.org/route",
                    false,
                    Content::Card("Route notes".into(), description.into()),
                ),
            ] {
                media.cache.insert(
                    url.into(),
                    Cached {
                        content,
                        gif,
                        last_seen: 0,
                    },
                );
            }
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, height),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        media.line(ui, "https://example.org/orbit.gif");
                        media.line(ui, "https://example.org/route");
                    });
                },
            );
            let meshes = ctx.tessellate(output.shapes.clone(), output.pixels_per_point);
            let image = meshes
                .iter()
                .find_map(|s| match &s.primitive {
                    egui::epaint::Primitive::Mesh(m) if m.texture_id == id => Some(m.calc_bounds()),
                    _ => None,
                })
                .unwrap();
            assert!(image.right() <= width && image.height() < height * 0.73);
            assert!((image.width() / image.height() - 2.).abs() < 0.02);
            let text = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.job.text == description => Some(&t.galley),
                    _ => None,
                })
                .unwrap();
            assert!(!text.elided && text.size().x <= width);
            (image.size(), text.rows.len())
        }
        let (narrow, wrapped) = layout(300., 600., PreviewSize::Standard);
        let (wide, lines) = layout(960., 740., PreviewSize::Standard);
        assert!(wide.x > narrow.x * 2. && wrapped > lines);
        assert!(layout(960., 740., PreviewSize::Large).0.x > wide.x);
        assert!(layout(960., 740., PreviewSize::Compact).0.x < wide.x);
    }

    #[test]
    fn previews_wait_for_permission_and_visibility() {
        let ctx = egui::Context::default();
        let mut media = Media {
            gifs: Mode::Off,
            cards: Mode::Click,
            fixture: Some(|_, _| Some(Preview::Card("Test".into(), String::new()))),
            ..Default::default()
        };
        let draw = |media: &mut Media, events| {
            ctx.run(
                egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(420., 250.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    media.begin(ctx, Some("room"));
                    egui::CentralPanel::default().show(ctx, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            media.line(ui, "https://example.org/disabled.gif");
                            media.line(ui, "https://example.org/article");
                            ui.add_space(500.);
                            media.line(ui, "https://example.org/offscreen");
                        });
                    });
                    media.finish(ctx);
                },
            )
        };
        let out = draw(&mut media, vec![]);
        assert!(media.flight.is_none());
        let button = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text == "Load preview" => {
                    Some(t.pos + egui::vec2(4., 4.))
                }
                _ => None,
            })
            .unwrap();
        for pressed in [true, false] {
            draw(
                &mut media,
                vec![
                    egui::Event::PointerMoved(button),
                    egui::Event::PointerButton {
                        pos: button,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(
            media
                .flight
                .as_ref()
                .is_some_and(|f| f.key.ends_with("/article"))
                || media.cache.contains_key("https://example.org/article")
        );
        let mut media = Media {
            fixture: Some(|_, _| None),
            ..Default::default()
        };
        let _ = ctx.run(Default::default(), |ctx| {
            media.begin(ctx, Some("room"));
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_clip_rect(egui::Rect::NOTHING);
                media.line(ui, "https://example.org/offscreen.gif");
            });
        });
        assert!(media.flight.is_none());
    }
}
