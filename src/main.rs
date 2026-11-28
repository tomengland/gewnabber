#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod network;
use eframe::egui::{self, Color32, RichText, Ui};
use network::{Command, Session, Update};
use std::{
    collections::VecDeque,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio_xmpp::jid::BareJid;

const GOLD: Color32 = Color32::from_rgb(246, 187, 78);
const MUTED: Color32 = Color32::from_rgb(157, 169, 181);
const RAIL: Color32 = Color32::from_rgb(22, 29, 36);
const LIMIT: usize = 32;

struct Chat {
    jid: BareJid,
    room: bool,
    ready: bool,
    draft: String,
    unread: usize,
    lines: VecDeque<(String, String, String)>,
}
impl Chat {
    fn label(&self) -> String {
        format!(
            "{} {}",
            if self.room { "#" } else { "@" },
            self.jid
                .node()
                .map_or(self.jid.domain().as_str(), |n| n.as_str())
        )
    }
}

#[derive(Default)]
struct App {
    account: String,
    password: String,
    host: String,
    nick: String,
    session: Option<Session>,
    online: bool,
    notice: String,
    chats: Vec<Chat>,
    selected: Option<usize>,
    dest: String,
    dm: bool,
}

fn address(input: &str, domain: &str) -> Option<BareJid> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    let jid: BareJid = if input.contains('@') {
        input.to_string()
    } else {
        format!("{input}@{domain}")
    }
    .parse()
    .ok()?;
    jid.node()?;
    Some(jid)
}

fn caption(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).monospace().small().color(MUTED));
}
fn action(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).strong().color(RAIL))
            .fill(GOLD)
            .min_size(egui::vec2(82., 32.)),
    )
    .clicked()
}

impl App {
    fn connect(&mut self, ctx: &egui::Context) {
        let Some(jid) = address(&self.account, "goonfleet.com") else {
            self.notice = "Enter a valid Jabber ID.".into();
            return;
        };
        if self.nick.trim().is_empty() {
            self.nick = jid.node().unwrap().to_string();
        }
        self.nick = self.nick.trim().into();
        if jid.with_resource_str(&self.nick).is_err() {
            self.notice = "Enter a valid room nickname.".into();
            return;
        }
        self.account = jid.to_string();
        self.notice.clear();
        self.chats.clear();
        self.selected = None;
        self.session = Some(network::start(
            jid,
            std::mem::take(&mut self.password),
            self.host.trim().into(),
            ctx.clone(),
        ));
    }
    fn command(&mut self, cmd: Command) -> bool {
        if self
            .session
            .as_ref()
            .is_some_and(|s| s.commands.try_send(cmd).is_ok())
        {
            true
        } else {
            self.notice = "Connection busy. Try again.".into();
            false
        }
    }
    fn chat(&mut self, jid: BareJid, room: bool) -> Option<usize> {
        if let Some(i) = self
            .chats
            .iter()
            .position(|c| c.jid == jid && c.room == room)
        {
            return Some(i);
        }
        if self.chats.len() >= LIMIT {
            self.notice = "Conversation limit reached. Close one to open another.".into();
            return None;
        }
        self.chats.push(Chat {
            jid,
            room,
            ready: !room,
            draft: String::new(),
            unread: 0,
            lines: VecDeque::new(),
        });
        Some(self.chats.len() - 1)
    }
    fn open(&mut self) {
        let Some((_, domain)) = self.account.split_once('@') else {
            return;
        };
        let service = if self.dm {
            domain.to_string()
        } else {
            format!("conference.{domain}")
        };
        let Some(jid) = address(&self.dest, &service) else {
            self.notice = "Enter a valid room or pilot address.".into();
            return;
        };
        let Some(i) = self.chat(jid.clone(), !self.dm) else {
            return;
        };
        self.selected = Some(i);
        self.notice.clear();
        if !self.dm && !self.chats[i].ready {
            if let Ok(full) = jid.with_resource_str(&self.nick) {
                self.command(Command::Join(full));
            }
        }
        self.dest.clear();
    }
    fn update_event(&mut self, event: Update) {
        match event {
            Update::Online => self.online = true,
            Update::End(reason) => {
                self.online = false;
                self.session = None;
                self.notice = reason;
            }
            Update::Notice(s) => self.notice = s,
            Update::Membership(jid, ready) => {
                if let Some(c) = self.chats.iter_mut().find(|c| c.room && c.jid == jid) {
                    c.ready = ready;
                    if !ready {
                        self.notice = format!(
                            "Room unavailable: {jid}. Check access and nickname before rejoining."
                        );
                    }
                }
            }
            Update::Line(jid, room, sender, text) => {
                if room && !self.chats.iter().any(|c| c.room && c.jid == jid) {
                    return;
                }
                if let Some(i) = self.chat(jid, room) {
                    let c = &mut self.chats[i];
                    if c.lines.len() == 200 {
                        c.lines.pop_front();
                    }
                    let mins = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs()
                        / 60;
                    c.lines.push_back((
                        format!("{:02}:{:02}", mins / 60 % 24, mins % 60),
                        sender,
                        text,
                    ));
                    if self.selected != Some(i) {
                        c.unread = c.unread.saturating_add(1);
                    }
                }
            }
        }
    }
    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(12.);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(33., 34.), egui::Sense::hover());
            for i in 0..3 {
                let x = rect.left() + 5. + i as f32 * 8.;
                let y = rect.top() + 6. + (i as f32 - 1.).abs() * 4.;
                ui.painter().line_segment(
                    [egui::pos2(x, y + 17.), egui::pos2(x + 6., y)],
                    egui::Stroke::new(4.0_f32, GOLD),
                );
            }
            ui.label(RichText::new("Gewnabber").strong().size(21.));
        });
        ui.add_space(22.);
        caption(ui, "GOONFLEET  /  JABBER");
        ui.separator();
        if self.online {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.dm, false, "Room");
                ui.selectable_value(&mut self.dm, true, "Direct message");
            });
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.dest).hint_text(if self.dm {
                    "Pilot name or JID"
                } else {
                    "Room name or JID"
                }),
            );
            if ui
                .button(if self.dm { "Open DM" } else { "Join room" })
                .clicked()
                || (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                self.open();
            }
            ui.add_space(16.);
            caption(ui, "CONVERSATIONS");
            egui::ScrollArea::vertical()
                .max_height((ui.available_height() - 90.).max(30.))
                .show(ui, |ui| {
                    for (i, c) in self.chats.iter_mut().enumerate() {
                        let mut label = c.label();
                        if c.unread > 0 {
                            label.push_str(&format!("  Â· {}", c.unread));
                        }
                        if ui
                            .selectable_label(self.selected == Some(i), label)
                            .on_hover_text(c.jid.to_string())
                            .clicked()
                        {
                            self.selected = Some(i);
                            c.unread = 0;
                        }
                    }
                });
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            if self.session.is_some()
                && ui
                    .button(if self.online {
                        "Sign out"
                    } else {
                        "Cancel connection"
                    })
                    .clicked()
            {
                self.session = None;
                self.online = false;
                self.notice.clear();
                self.chats.clear();
                self.selected = None;
            }
            caption(
                ui,
                if self.online {
                    "â—  ONLINE"
                } else if self.session.is_some() {
                    "â—Œ  CONNECTING"
                } else {
                    "â—‹  OFFLINE"
                },
            );
        });
    }

    fn login(&mut self, ui: &mut Ui) {
        ui.add_space((ui.available_height() * 0.13).min(90.));
        ui.set_max_width(420.);
        caption(ui, "ACCOUNT ACCESS");
        ui.heading(RichText::new("Fleet sign-in").size(34.));
        ui.label("Connect with your Jabber account.");
        ui.add_space(14.);
        let mut enter = false;
        ui.add_enabled_ui(self.session.is_none(), |ui| {
            ui.label("Jabber ID");
            ui.add(
                egui::TextEdit::singleline(&mut self.account)
                    .hint_text("pilot@goonfleet.com")
                    .desired_width(f32::INFINITY),
            );
            ui.label("Password");
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.password)
                    .password(true)
                    .desired_width(f32::INFINITY),
            );
            enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.collapsing("Connection options", |ui| {
                ui.label("Connect server");
                ui.add(egui::TextEdit::singleline(&mut self.host).hint_text("Automatic discovery"));
                ui.label("Room nickname");
                ui.add(egui::TextEdit::singleline(&mut self.nick).hint_text("Account name"));
            });
        });
        ui.add_space(8.);
        let enabled =
            self.session.is_none() && !self.account.trim().is_empty() && !self.password.is_empty();
        if action(
            ui,
            if self.session.is_some() {
                "Connectingâ€¦"
            } else {
                "Connect"
            },
            enabled,
        ) || (enabled && enter)
        {
            self.connect(ui.ctx());
        }
    }
    fn conversation(&mut self, ui: &mut Ui, i: usize) {
        let c = &mut self.chats[i];
        c.unread = 0;
        ui.horizontal(|ui| {
            caption(
                ui,
                if c.room {
                    "FLEET ROOM"
                } else {
                    "DIRECT MESSAGE"
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button(if c.room { "Leave room" } else { "Close DM" })
                    .clicked()
                {
                    self.selected = None;
                }
            });
        });
        if self.selected.is_none() {
            let c = self.chats.remove(i);
            if c.room
                && let Ok(full) = c.jid.with_resource_str(&self.nick)
            {
                self.command(Command::Leave(full));
            }
            return;
        }
        ui.heading(c.label());
        ui.weak(c.jid.to_string());
        ui.separator();
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            let mut send = false;
            ui.horizontal(|ui| {
                let response = ui.add_enabled(
                    c.ready,
                    egui::TextEdit::singleline(&mut c.draft)
                        .char_limit(4096)
                        .desired_width((ui.available_width() - 96.).max(80.))
                        .hint_text("Write a messageâ€¦"),
                );
                send = action(ui, "Send", c.ready && !c.draft.trim().is_empty())
                    || (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                if send {
                    response.request_focus();
                }
            });
            ui.separator();
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt((&c.jid, c.room))
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if c.lines.is_empty() {
                            ui.weak(if c.ready {
                                "No messages yet."
                            } else {
                                "Waiting for room membershipâ€¦"
                            });
                        }
                        for (time, sender, body) in &c.lines {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(sender).strong().color(GOLD));
                                caption(ui, &format!("{time} UTC"));
                            });
                            ui.add(egui::Label::new(body).wrap());
                            ui.add_space(4.);
                        }
                    });
            });
            send
        })
        .inner
        .then(|| {
            let c = &self.chats[i];
            if c.ready
                && !c.draft.trim().is_empty()
                && self.command(Command::Send(c.jid.clone(), c.room, c.draft.clone()))
            {
                self.chats[i].draft.clear();
            }
        });
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        for _ in 0..128 {
            let Some(s) = self.session.as_mut() else {
                break;
            };
            match s.updates.try_recv() {
                Ok(e) => self.update_event(e),
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                    self.update_event(Update::End("Connection closed.".into()));
                    break;
                }
                Err(_) => break,
            }
        }
        egui::SidePanel::left("rail")
            .exact_width(222.)
            .resizable(false)
            .frame(egui::Frame::new().fill(RAIL).inner_margin(16))
            .show(ctx, |ui| self.sidebar(ui));
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(15, 20, 25))
                    .inner_margin(24),
            )
            .show(ctx, |ui| {
                if !self.notice.is_empty() {
                    ui.colored_label(GOLD, &self.notice);
                    ui.separator();
                }
                if !self.online {
                    self.login(ui);
                } else if let Some(i) = self.selected {
                    self.conversation(ui, i);
                } else {
                    ui.add_space(40.);
                    caption(ui, "FLEET COMMS");
                    ui.heading("Open a conversation");
                    ui.label("Join a room or enter a pilotâ€™s Jabber ID in the sidebar.");
                }
            });
    }
}
fn main() -> eframe::Result<()> {
    let _ = tokio_xmpp::rustls::crypto::ring::default_provider().install_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([920., 620.])
            .with_min_inner_size([660., 480.]),
        ..Default::default()
    };
    eframe::run_native(
        "Gewnabber",
        options,
        Box::new(|cc| {
            let mut style = (*cc.egui_ctx.style()).clone();
            style.visuals = egui::Visuals::dark();
            style.visuals.selection.bg_fill = Color32::from_rgb(79, 65, 38);
            style.spacing.item_spacing = egui::vec2(8., 8.);
            style.spacing.button_padding = egui::vec2(10., 5.);
            cc.egui_ctx.set_style(style);
            Ok(Box::<App>::default())
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_short_names_and_preserves_explicit_service() {
        assert_eq!(
            address(" elysium ", "conference.goonfleet.com")
                .unwrap()
                .to_string(),
            "elysium@conference.goonfleet.com"
        );
        assert_eq!(
            address("pilot@elsewhere.test", "goonfleet.com")
                .unwrap()
                .to_string(),
            "pilot@elsewhere.test"
        );
        assert!(address("", "goonfleet.com").is_none());
        assert!(address("pilot@goonfleet.com/resource", "goonfleet.com").is_none());
    }

    #[test]
    fn scrollback_evicts_oldest_and_late_room_echo_does_not_reopen() {
        let mut app = App::default();
        let jid = address("elysium", "conference.goonfleet.com").unwrap();
        app.chat(jid.clone(), true);
        for n in 0..205 {
            app.update_event(Update::Line(
                jid.clone(),
                true,
                "Pilot".into(),
                n.to_string(),
            ));
        }
        assert_eq!(app.chats[0].lines.len(), 200);
        assert_eq!(app.chats[0].lines[0].2, "5");
        app.chats.clear();
        app.update_event(Update::Line(jid, true, "Pilot".into(), "late echo".into()));
        assert!(app.chats.is_empty());
    }
}
