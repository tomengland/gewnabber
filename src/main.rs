#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
#[cfg(unix)]
mod desktop;
mod instance;
mod media;
mod network;
mod session;
mod storage;
#[cfg(windows)]
mod tray;
use eframe::egui::{self, Color32, RichText, Ui};
use network::{Command, LineSource, Session, Update};
use std::{
    collections::{BTreeSet, VecDeque},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio_xmpp::jid::{BareJid, Jid};

const ACCENT: Color32 = Color32::from_rgb(32, 83, 178);
const MUTED: Color32 = Color32::from_rgb(86, 99, 118);
const RAIL: Color32 = Color32::from_rgb(242, 245, 249);
const INK: Color32 = Color32::from_rgb(29, 38, 53);
const LIMIT: usize = 32;
/// How far our clock may differ from the server's when matching a replayed line
/// against one we received live.
const REPLAY_SKEW_MS: i64 = 120_000;

struct Chat {
    jid: Jid,
    room: bool,
    ready: bool,
    nicks: BTreeSet<String>,
    topic: String,
    topic_seen: bool,
    topic_alert: bool,
    mentions: usize,
    pending_roster: Option<(String, BTreeSet<String>)>,
    draft: String,
    completion: Option<NickCompletion>,
    unread: usize,
    history_since: Option<i64>,
    lines: VecDeque<storage::Line>,
    seen: VecDeque<storage::Seen>,
    text_heights: VecDeque<f32>,
    text_layout: (f32, f32),
    line_bytes: usize,
}
impl Chat {
    fn append(&mut self, sender: Option<String>, text: String) {
        let mins = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            / 60;
        let line = (
            format!("{:02}:{:02}", mins / 60 % 24, mins % 60),
            sender,
            text,
        );
        self.line_bytes += storage::line_bytes(&line);
        while self.lines.len() >= storage::BUFFER_LIMIT || self.line_bytes > storage::BUFFER_BYTES {
            let Some(old) = self.lines.pop_front() else {
                break;
            };
            self.line_bytes -= storage::line_bytes(&old);
            self.text_heights.pop_front();
        }
        self.lines.push_back(line);
        self.text_heights.push_back(0.);
    }
    fn sidebar_label(&self, counts: ChannelCounts) -> String {
        let mut label = self.label();
        if self.unread > 0 && (!self.room || counts != ChannelCounts::Mentions) {
            label.push_str(&format!("  ({})", self.unread));
        }
        if self.room && self.mentions > 0 && counts != ChannelCounts::Messages {
            label.push_str(&format!("  @{}", self.mentions));
        }
        label
    }
    fn label(&self) -> String {
        if let Some(nick) = self.jid.resource() {
            return format!("@{nick}");
        }
        format!(
            "{}{}",
            if self.room { "#" } else { "@" },
            self.jid
                .node()
                .map_or(self.jid.domain().as_str(), |n| n.as_str())
        )
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ChannelCounts {
    #[default]
    Mentions,
    Messages,
    Both,
}
impl ChannelCounts {
    const OPTIONS: [Self; 3] = [Self::Mentions, Self::Messages, Self::Both];
    fn label(self) -> &'static str {
        match self {
            Self::Mentions => "Username mentions only",
            Self::Messages => "New messages only",
            Self::Both => "Messages and mentions",
        }
    }
}

#[derive(Default)]
struct App {
    #[cfg(unix)]
    desktop: Option<desktop::Tray>,
    logo: Option<egui::TextureHandle>,
    account: String,
    password: String,
    session_login: Option<storage::Login>,
    save_login: bool,
    established: bool,
    retry_at: Option<std::time::Instant>,
    manual_sign_in: bool,
    storage: Option<storage::Storage>,
    log_folder_edit: String,
    log_policy_edit: Option<storage::LogPolicy>,
    host: String,
    nick: String,
    session: Option<Session>,
    online: bool,
    notice: String,
    chats: Vec<Chat>,
    selected: Option<usize>,
    dest: String,
    dm: bool,
    channels_hidden: bool,
    nicks_hidden: bool,
    settings_open: bool,
    show_activity: bool,
    roster_serial: u64,
    media: media::Media,
    channel_counts: ChannelCounts,
    flash_mentions: bool,
    flash_topics: bool,
    popups: std::sync::Arc<network::PopupSettings>,
}

fn mentioned(text: &str, nick: &str) -> bool {
    let nick = nick.to_lowercase();
    if nick.is_empty() {
        return false;
    }
    let body = text.to_lowercase();
    let name_char = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-');
    body.match_indices(&nick).any(|(start, _)| {
        !body[..start].chars().next_back().is_some_and(name_char)
            && !body[start + nick.len()..]
                .chars()
                .next()
                .is_some_and(name_char)
    })
}

struct NickCompletion {
    start: usize,
    prefix: String,
    nick: String,
}

fn complete_nick(
    draft: &mut String,
    caret: usize,
    nicks: &BTreeSet<String>,
    cycle: &mut Option<NickCompletion>,
) -> Option<usize> {
    let end = draft
        .char_indices()
        .nth(caret)
        .map_or(draft.len(), |(i, _)| i);
    let previous = cycle.take().filter(|c| {
        draft.get(c.start..end).and_then(|s| s.strip_suffix(": ")) == Some(c.nick.as_str())
    });
    let (start, prefix, stop, last) = if let Some(c) = previous {
        (c.start, c.prefix, end, Some(c.nick))
    } else {
        let start = draft[..end]
            .trim_end_matches(|c: char| !c.is_whitespace())
            .len();
        let prefix = draft[start..end]
            .trim_start_matches(['@', '&'])
            .to_lowercase();
        if prefix.is_empty() {
            return None;
        }
        let tail = &draft[end..];
        let suffix = tail.strip_prefix(':').unwrap_or(tail);
        let stop = draft.len() - suffix.strip_prefix(' ').unwrap_or(suffix).len();
        (start, prefix, stop, None)
    };
    let available =
        4096usize.saturating_sub(draft[..start].chars().count() + draft[stop..].chars().count());
    let matches =
        |n: &&String| n.chars().count() + 2 <= available && n.to_lowercase().starts_with(&prefix);
    let next = last
        .as_ref()
        .and_then(|last| {
            use std::ops::Bound::{Excluded, Unbounded};
            nicks
                .range::<String, _>((Excluded(last), Unbounded))
                .find(matches)
        })
        .or_else(|| nicks.iter().find(matches))?;
    let replacement = format!("{next}: ");
    draft.replace_range(start..stop, &replacement);
    *cycle = Some(NickCompletion {
        start,
        prefix,
        nick: next.clone(),
    });
    Some(draft[..start + replacement.len()].chars().count())
}

fn log_key(jid: &Jid, room: bool) -> std::borrow::Cow<'_, str> {
    // A leading slash cannot occur in a bare room JID. Keep existing room archives readable.
    if room {
        jid.as_str().into()
    } else {
        format!("/dm/{jid}").into()
    }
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

fn nick_color(ui: &Ui, nick: &str) -> Color32 {
    const COLORS: [Color32; 5] = [
        ACCENT,
        Color32::from_rgb(14, 107, 98),
        Color32::from_rgb(146, 72, 25),
        Color32::from_rgb(113, 65, 155),
        Color32::from_rgb(154, 56, 87),
    ];
    let index = nick.bytes().fold(0u32, |hash, b| {
        hash.wrapping_mul(31).wrapping_add(u32::from(b))
    });
    let color = COLORS[index as usize % COLORS.len()];
    if ui.visuals().dark_mode {
        color.lerp_to_gamma(Color32::WHITE, 0.56)
    } else {
        color
    }
}

fn muted(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(166, 180, 198)
    } else {
        MUTED
    }
}
fn caption(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).strong().size(12.).color(muted(ui)));
}
fn action(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).strong().color(Color32::WHITE))
            .fill(ACCENT)
            .min_size(egui::vec2(82., 32.)),
    )
    .clicked()
}

fn preference_file(name: &str) -> Option<std::path::PathBuf> {
    use std::{env, path::PathBuf};
    let base = if cfg!(windows) {
        env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    }?;
    Some(base.join("Gewnabber").join(name))
}

impl App {
    fn settings(&mut self, ctx: &egui::Context) {
        egui::Window::new("Settings")
            .open(&mut self.settings_open)
            .collapsible(false)
            .resizable(false)
            .vscroll(true)
            .default_width(320.)
            .show(ctx, |ui| {
                ui.spacing_mut().interact_size.y = 30.;
                ui.spacing_mut().item_spacing.y = 8.;
                ui.style_mut()
                    .text_styles
                    .insert(egui::TextStyle::Button, egui::FontId::proportional(16.));
                ui.style_mut()
                    .text_styles
                    .insert(egui::TextStyle::Body, egui::FontId::proportional(16.));
                ui.strong("Appearance");
                let mut theme = ctx.theme();
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut theme, egui::Theme::Light, "Light");
                    ui.selectable_value(&mut theme, egui::Theme::Dark, "Dark");
                });
                if theme != ctx.theme() {
                    ctx.set_theme(theme);
                    if save_preference(
                        "theme",
                        if theme == egui::Theme::Dark {
                            "dark"
                        } else {
                            "light"
                        },
                    )
                    .is_none()
                    {
                        self.notice = "Could not save your theme preference.".into();
                    }
                }
                ui.separator();
                ui.strong("Conversation logs");
                if let Some(store) = &mut self.storage {
                    use storage::Retention::*;
                    let draft = self.log_policy_edit.get_or_insert(store.policy);
                    egui::ComboBox::from_label("Keep on disk").selected_text(draft.retention.label()).show_ui(ui, |ui| {
                        for choice in [Off, Last2000, Last5000, Everything] {
                            ui.selectable_value(&mut draft.retention, choice, choice.label());
                        }
                    });
                    ui.add_enabled_ui(draft.retention != Off, |ui| {
                        ui.checkbox(&mut draft.private, "Include direct and private messages");
                    });
                    if draft.retention != store.policy.retention && matches!(draft.retention, Last2000 | Last5000) {
                        ui.label("Applying this limit removes older lines per conversation from this archive.");
                    }
                    if ui.add_enabled(*draft != store.policy, egui::Button::new("Apply logging settings")).clicked()
                        && let Err(err) = store.set_policy(*draft) {
                        self.notice = format!("Could not save logging settings: {err}");
                    }
                }
                ui.label("Log folder");
                ui.text_edit_singleline(&mut self.log_folder_edit);
                if let Some(store) = &mut self.storage {
                    if let Some(err) = &store.log_error { ui.colored_label(ui.visuals().error_fg_color, err); }
                    ui.horizontal(|ui| {
                        if ui.button("Default folder").clicked() && let Some(path) = preference_file("logs") {
                            self.log_folder_edit = path.display().to_string();
                        }
                        let folder = std::path::Path::new(self.log_folder_edit.trim());
                        if ui.add_enabled(folder != store.folder || store.log_error.is_some(), egui::Button::new("Use folder")).clicked() {
                            match store.change_folder(folder) {
                                Ok(()) => self.notice = "Channel log folder saved.".into(),
                                Err(err) => self.notice = format!("Could not change log folder: {err}"),
                            }
                        }
                    });
                }
                ui.separator();
                self.media.settings(ui, &mut self.notice);
                ui.separator();
                ui.strong("Conversation alerts");
                let previous = self.channel_counts;
                egui::ComboBox::from_label("Channel counts")
                    .selected_text(previous.label())
                    .show_ui(ui, |ui| {
                        for mode in ChannelCounts::OPTIONS {
                            ui.selectable_value(&mut self.channel_counts, mode, mode.label());
                        }
                    });
                if previous != self.channel_counts && save_preference("channel-counts", self.channel_counts.label()).is_none() {
                    self.notice = "Could not save your channel count preference.".into();
                }
                let mut popup = self.popups.director.load(std::sync::atomic::Ordering::Relaxed);
                let mut room_popup = self.popups.room_ping.load(std::sync::atomic::Ordering::Relaxed);
                for (value, label, key) in [
                    (&mut self.flash_mentions, "Pulse when my name is mentioned", "flash-mentions"),
                    (&mut self.flash_topics, "Pulse when a room topic changes", "flash-topics"),
                    (&mut popup, "Bring directorbot messages to the front", "director-popup"),
                    (&mut room_popup, "Bring !bping all messages to the front", "room-ping-popup"),
                ] {
                    if ui.checkbox(value, label).changed() && save_preference(key, &value.to_string()).is_none() {
                        self.notice = "Could not save your alert preference.".into();
                    }
                }
                self.popups.director.store(popup, std::sync::atomic::Ordering::Relaxed);
                self.popups.room_ping.store(room_popup, std::sync::atomic::Ordering::Relaxed);
                #[cfg(unix)]
                if ui.button("Quit Gewnabber").clicked() {
                    desktop::quit(ctx);
                }
                ui.strong("Conversation activity");
                if ui
                    .checkbox(&mut self.show_activity, "Show joins and parts")
                    .changed()
                {
                    let saved = save_preference("show-join-parts", &self.show_activity.to_string());
                    if saved.is_none() {
                        self.notice = "Could not save your activity preference.".into();
                    }
                }
            });
    }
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
        self.media.clear();
        self.selected = None;
        self.established = false;
        self.save_login = !self.manual_sign_in;
        self.session_login = Some(storage::Login {
            account: self.account.clone(),
            host: self.host.trim().into(),
            nick: self.nick.clone(),
            password: std::mem::take(&mut self.password),
        });
        self.start_attempt(jid, ctx);
    }
    fn start_attempt(&mut self, jid: BareJid, ctx: &egui::Context) {
        let login = self.session_login.as_ref().unwrap();
        self.retry_at = None;
        self.session = Some(network::start(
            jid,
            login.password.clone(),
            login.host.clone(),
            ctx.clone(),
            login.nick.clone(),
            self.popups.clone(),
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
    fn chat(&mut self, jid: impl Into<Jid>, room: bool) -> Option<usize> {
        let jid = jid.into();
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
        let mut history = Default::default();
        if let Some(store) = &self.storage
            && store.policy.logs(room)
        {
            match store.tail(&self.account, &log_key(&jid, room)) {
                Ok(tail) => history = tail,
                Err(err) => self.notice = format!("Could not restore channel history: {err}"),
            }
        }
        self.chats.push(Chat {
            jid,
            room,
            ready: !room,
            nicks: BTreeSet::new(),
            topic: String::new(),
            topic_seen: false,
            topic_alert: false,
            mentions: 0,
            pending_roster: None,
            draft: String::new(),
            completion: None,
            unread: 0,
            line_bytes: history.0.iter().map(storage::line_bytes).sum(),
            text_heights: vec![0.; history.0.len()].into(),
            text_layout: (0., 0.),
            lines: history.0,
            history_since: history.1,
            seen: history.2,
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
                self.command(Command::Join(full, self.chats[i].history_since));
            }
        }
        self.dest.clear();
    }
    fn update_event(&mut self, event: Update) {
        match event {
            Update::Online => {
                if self.online {
                    return;
                }
                self.online = true;
                self.notice.clear();
                if self.established {
                    self.update_event(Update::Rejoin);
                    return;
                }
                self.established = true;
                if self.save_login
                    && let Some(login) = &self.session_login
                {
                    if let Err(err) = login.save() {
                        self.notice = format!(
                            "Connected. Could not save sign-in in the system credential store: {err}"
                        );
                    }
                } else if self.manual_sign_in
                    && let Err(err) = storage::Login::forget()
                {
                    self.notice = format!("Could not clear saved sign-in: {err}");
                }
                if let Some(store) = &self.storage {
                    match store.rooms(&self.account) {
                        Ok(rooms) => {
                            for room in rooms {
                                if let Ok(jid) = room.parse::<BareJid>()
                                    && let Ok(full) = jid.with_resource_str(&self.nick)
                                    && let Some(i) = self.chat(jid, true)
                                {
                                    self.selected.get_or_insert(i);
                                    self.command(Command::Join(full, self.chats[i].history_since));
                                }
                            }
                        }
                        Err(err) => self.notice = format!("Could not restore rooms: {err}"),
                    }
                }
            }
            Update::Rejoin => {
                let mut joins = Vec::new();
                for c in self.chats.iter_mut().filter(|c| c.room) {
                    c.ready = false;
                    c.nicks.clear();
                    c.pending_roster = None;
                    c.topic_seen = false;
                    if let Ok(full) = c.jid.to_bare().with_resource_str(&self.nick) {
                        joins.push(Command::Join(full, c.history_since));
                    }
                }
                for join in joins {
                    self.command(join);
                }
            }
            Update::End(reason) if self.established => self.update_event(Update::Retry(reason)),
            Update::Retry(reason) => {
                self.online = false;
                self.session = None;
                self.retry_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
                self.notice = format!("{reason} Reconnecting in 5 seconds.");
            }
            Update::End(reason) => {
                self.online = false;
                self.session = None;
                self.session_login = None;
                self.notice = reason;
            }
            Update::Notice(s) => self.notice = s,
            Update::Topic(room, topic, live) => {
                if let Some(c) = self
                    .chats
                    .iter_mut()
                    .find(|c| c.room && c.jid.as_str() == room.as_str())
                {
                    c.topic_alert |= self.flash_topics && live && c.topic_seen && c.topic != topic;
                    c.topic_seen = true;
                    c.topic = topic;
                }
            }
            Update::Roster(room, id, nicks) => {
                if let Some(c) = self
                    .chats
                    .iter_mut()
                    .find(|c| c.room && c.jid.as_str() == room.as_str())
                    && c.pending_roster
                        .as_ref()
                        .is_some_and(|(request, _)| request == &id)
                    && let Some((_, departed)) = c.pending_roster.take()
                {
                    c.nicks
                        .extend(nicks.into_iter().filter(|nick| !departed.contains(nick)));
                }
            }
            Update::Presence {
                room,
                nick,
                present,
                own,
            } => {
                if let Some(c) = self
                    .chats
                    .iter_mut()
                    .find(|c| c.room && c.jid.as_str() == room.as_str())
                {
                    let was_ready = c.ready;
                    if own {
                        c.ready = present;
                        if present
                            && !was_ready
                            && let Some(store) = &self.storage
                            && let Err(err) = store.set_joined(&self.account, room.as_str(), true)
                        {
                            self.notice = format!("Could not remember room: {err}");
                        }
                        if !present {
                            c.topic_seen = false;
                            c.nicks.clear();
                            c.pending_roster = None;
                            self.notice = format!(
                                "Room unavailable: {room}. Check access and nickname before rejoining."
                            );
                        }
                    }
                    if let Some(nick) = nick {
                        let changed = if present {
                            c.nicks.insert(nick.clone())
                        } else {
                            if let Some((_, departed)) = &mut c.pending_roster {
                                departed.insert(nick.clone());
                            }
                            c.nicks.remove(&nick)
                        };
                        if self.show_activity && was_ready && changed && !own {
                            c.append(
                                None,
                                format!("{nick} {}", if present { "joined" } else { "left" }),
                            );
                            if let Some(store) = &self.storage
                                && let Err(err) = store.append(
                                    &self.account,
                                    room.as_str(),
                                    c.lines.back().unwrap(),
                                )
                            {
                                self.notice = format!("Could not write channel log: {err}");
                            }
                        }
                    }
                    if own && present && !was_ready && self.session.is_some() {
                        self.roster_serial += 1;
                        let id = format!("occupants-{}", self.roster_serial);
                        c.pending_roster = Some((id.clone(), BTreeSet::new()));
                        self.command(Command::Roster(room, id));
                    }
                }
            }
            Update::Line(jid, source, sender, text) => {
                let bare = jid.to_bare();
                let room = matches!(
                    source,
                    LineSource::Room
                        | LineSource::RoomHistory(_)
                        | LineSource::LiveOccupant
                        | LineSource::RoomPing
                );
                let private = source == LineSource::Private
                    || (!room
                        && jid.resource().is_some()
                        && self
                            .chats
                            .iter()
                            .any(|c| c.jid == jid || (c.room && c.jid.as_str() == bare.as_str())));
                let sender = if private && source == LineSource::Direct {
                    jid.resource().map_or(sender, |nick| nick.to_string())
                } else {
                    sender
                };
                let jid = if private { jid } else { bare.into() };
                if room && !self.chats.iter().any(|c| c.room && c.jid == jid) {
                    return;
                }
                if let Some(i) = self.chat(jid, room) {
                    let c = &mut self.chats[i];
                    let replay = matches!(source, LineSource::RoomHistory(_));
                    let stamp = match source {
                        LineSource::RoomHistory(stamp) => stamp,
                        _ => None,
                    };
                    if room {
                        let now = chrono::Utc::now().timestamp_millis();
                        let key = storage::fingerprint(&sender, &text);
                        if let Some(at) = stamp {
                            // Servers replay history inclusively and on their own clock, so
                            // a join can resend lines this buffer already holds.
                            c.history_since = c.history_since.max(Some(at));
                            if c.seen.iter().any(|&(seen, exact, k)| {
                                k == key
                                    && if exact {
                                        seen == at
                                    } else {
                                        (seen - at).abs() <= REPLAY_SKEW_MS
                                    }
                            }) {
                                return;
                            }
                        } else if !replay {
                            c.history_since = Some(now);
                        }
                        if c.seen.len() >= storage::BUFFER_LIMIT {
                            c.seen.pop_front();
                        }
                        c.seen
                            .push_back((stamp.unwrap_or(now), stamp.is_some(), key));
                    }
                    if matches!(source, LineSource::LiveOccupant | LineSource::RoomPing) {
                        if sender != self.nick
                            && (mentioned(&text, &self.nick)
                                || self
                                    .account
                                    .split_once('@')
                                    .is_some_and(|(name, _)| mentioned(&text, name)))
                        {
                            c.mentions = c.mentions.saturating_add(1);
                        }
                        c.nicks.insert(sender.clone());
                    }
                    if matches!(source, LineSource::DirectorPing | LineSource::RoomPing) {
                        self.selected = Some(i);
                    }
                    let incoming =
                        !replay && !(source == LineSource::LiveOccupant && sender == self.nick);
                    c.append(Some(sender), text);
                    if let Some(store) = &self.storage
                        && store.policy.logs(room)
                        && let Err(err) = store.append_stamped(
                            &self.account,
                            &log_key(&c.jid, room),
                            c.lines.back().unwrap(),
                            stamp,
                        )
                    {
                        self.notice = format!("Could not write channel log: {err}");
                    }
                    if incoming && self.selected != Some(i) {
                        c.unread = c.unread.saturating_add(1);
                    }
                }
            }
        }
    }
    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(12.);
        ui.horizontal(|ui| {
            if let Some(logo) = &self.logo {
                ui.image((logo.id(), egui::vec2(32., 32.)));
            }
            ui.label(RichText::new("Gewnabber").strong().size(21.));
        });
        ui.add_space(22.);
        if self.online {
            egui::CollapsingHeader::new("New conversation")
                .default_open(self.chats.is_empty())
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.dm, false, "Room");
                        ui.selectable_value(&mut self.dm, true, "Direct message");
                    });
                    let field = ui.add(egui::TextEdit::singleline(&mut self.dest).hint_text(
                        if self.dm {
                            "Pilot name or JID"
                        } else {
                            "Room name or JID"
                        },
                    ));
                    if ui
                        .button(if self.dm { "Open DM" } else { "Join room" })
                        .clicked()
                        || (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    {
                        self.open();
                    }
                });
            ui.add_space(16.);
            caption(ui, "Conversations");
            egui::ScrollArea::vertical()
                .max_height((ui.available_height() - 90.).max(30.))
                .show(ui, |ui| {
                    for (i, c) in self.chats.iter_mut().enumerate() {
                        let label = c.sidebar_label(self.channel_counts);
                        let response = ui
                            .add_sized(
                                [ui.available_width(), 24.],
                                egui::Button::selectable(self.selected == Some(i), label),
                            )
                            .on_hover_text(c.jid.to_string());
                        if ui.is_rect_visible(response.rect)
                            && ((self.flash_mentions && c.mentions > 0)
                                || (self.flash_topics && c.topic_alert))
                        {
                            let phase = ui.input(|i| i.time) * std::f64::consts::TAU / 3.2;
                            let alpha = (140. + 110. * phase.cos()) as u8;
                            let red = Color32::from_rgba_unmultiplied(225, 59, 65, alpha);
                            ui.painter().rect_stroke(
                                response.rect.shrink(1.),
                                6.,
                                (2., red),
                                egui::StrokeKind::Inside,
                            );
                            if ui.input(|i| i.focused) {
                                ui.ctx()
                                    .request_repaint_after(std::time::Duration::from_millis(40));
                            }
                        }
                        if response.clicked() {
                            c.mentions = 0;
                            c.topic_alert = false;
                            self.selected = Some(i);
                            c.unread = 0;
                        }
                    }
                });
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            if self.session_login.is_some()
                && ui
                    .button(if self.established {
                        "Sign out"
                    } else {
                        "Cancel connection"
                    })
                    .clicked()
            {
                network::disconnect();
                self.session = None;
                self.session_login = None;
                self.established = false;
                self.retry_at = None;
                self.online = false;
                self.notice.clear();
                if let Err(err) = storage::Login::forget() {
                    self.notice = format!("Could not remove saved sign-in: {err}");
                }
                self.chats.clear();
                self.media.clear();
                self.selected = None;
            }
            if self.online {
                ui.add(
                    egui::Label::new(RichText::new(&self.account).small().color(muted(ui)))
                        .truncate(),
                )
                .on_hover_text(&self.account);
            }
            caption(
                ui,
                if self.online {
                    "Connected"
                } else if self.established {
                    "Reconnecting"
                } else if self.session.is_some() {
                    "Connecting"
                } else {
                    "Offline"
                },
            );
        });
    }

    fn login(&mut self, ui: &mut Ui) {
        ui.add_space((ui.available_height() * 0.13).min(90.));
        ui.set_width(ui.available_width().min(420.));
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
            let mut remember = !self.manual_sign_in;
            if ui
                .checkbox(&mut remember, "Sign in automatically on this device")
                .changed()
            {
                self.manual_sign_in = !remember;
            }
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
                "Connecting..."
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
            ui.add(egui::Label::new(RichText::new(c.label()).strong().size(21.)).truncate())
                .on_hover_text(c.jid.to_string());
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
                && let Ok(full) = c.jid.to_bare().with_resource_str(&self.nick)
            {
                self.command(Command::Leave(full));
                if let Some(store) = &self.storage
                    && let Err(err) = store.set_joined(&self.account, c.jid.as_str(), false)
                {
                    self.notice = format!("Could not forget room: {err}");
                }
            }
            return;
        }
        if c.room {
            egui::Frame::new()
                .fill(ui.visuals().faint_bg_color)
                .corner_radius(8)
                .inner_margin(8)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::CollapsingHeader::new("Channel topic")
                        .id_salt((&c.jid, "topic"))
                        .default_open(true)
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(76.)
                                .id_salt((&c.jid, "topic-text"))
                                .show(ui, |ui| {
                                    ui.label(if c.topic.is_empty() {
                                        "No topic set."
                                    } else {
                                        &c.topic
                                    });
                                });
                        });
                });
        }
        ui.separator();
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            let mut send = false;
            egui::Frame::new()
                .fill(ui.visuals().faint_bg_color)
                .corner_radius(12)
                .inner_margin(7)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let id = ui.make_persistent_id(("composer", &c.jid, c.room));
                        if c.room
                            && c.ready
                            && ui.memory(|m| m.has_focus(id))
                            && ui
                                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab))
                            && let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id)
                            && let Some(cursor) = state.cursor.char_range()
                            && cursor.primary.index == cursor.secondary.index
                            && let Some(pos) = complete_nick(
                                &mut c.draft,
                                cursor.primary.index,
                                &c.nicks,
                                &mut c.completion,
                            )
                        {
                            state
                                .cursor
                                .set_char_range(Some(egui::text::CCursorRange::one(
                                    egui::text::CCursor::new(pos),
                                )));
                            egui::TextEdit::store_state(ui.ctx(), id, state);
                        }
                        let response = ui.add_enabled(
                            c.ready,
                            egui::TextEdit::singleline(&mut c.draft)
                                .id(id)
                                .lock_focus(c.room)
                                .frame(false)
                                .margin(egui::Margin::symmetric(6, 6))
                                .min_size(egui::vec2(0., 32.))
                                .vertical_align(egui::Align::Center)
                                .char_limit(4096)
                                .desired_width(
                                    (ui.available_width()
                                        - 82.
                                        - ui.spacing().item_spacing.x
                                        - 12.)
                                        .max(16.),
                                )
                                .hint_text("Write a message..."),
                        );
                        if response.changed() || !response.has_focus() {
                            c.completion = None;
                        }
                        send = action(ui, "Send", c.ready && !c.draft.trim().is_empty())
                            || (response.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                        if send {
                            response.request_focus();
                        }
                    })
                });
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt((&c.jid, c.room))
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if c.lines.is_empty() {
                            ui.weak(if c.ready {
                                "No messages yet."
                            } else {
                                "Waiting for room membership..."
                            });
                        }
                        ui.spacing_mut().item_spacing.y = 3.;
                        let layout = (ui.available_width(), ui.ctx().pixels_per_point());
                        if c.text_layout != layout {
                            c.text_heights.iter_mut().for_each(|height| *height = 0.);
                            c.text_layout = layout;
                        }
                        for ((time, sender, body), height) in
                            c.lines.iter().zip(&mut c.text_heights)
                        {
                            let Some(sender) = sender else {
                                if self.show_activity {
                                    ui.label(
                                        RichText::new(format!("{time}   {body}"))
                                            .small()
                                            .color(muted(ui)),
                                    );
                                }
                                continue;
                            };
                            // Reuse the measured height above and below the viewport so
                            // egui can release those messages' glyph meshes between frames.
                            let top = ui.next_widget_position().y;
                            if *height > 0.
                                && (top > ui.clip_rect().bottom()
                                    || top + *height < ui.clip_rect().top())
                            {
                                ui.allocate_space(egui::vec2(0., *height));
                                self.media.line(ui, body);
                                continue;
                            }
                            let mut line = egui::text::LayoutJob::default();
                            for (part, gap, font, color) in [
                                (time.as_str(), 0., egui::FontId::monospace(12.), muted(ui)),
                                (
                                    sender.as_str(),
                                    9.,
                                    egui::FontId::monospace(14.),
                                    nick_color(ui, sender),
                                ),
                                (
                                    body.as_str(),
                                    8.,
                                    egui::FontId::proportional(15.),
                                    ui.visuals().text_color(),
                                ),
                            ] {
                                line.append(
                                    part,
                                    gap,
                                    egui::TextFormat {
                                        font_id: font,
                                        color,
                                        ..Default::default()
                                    },
                                );
                            }
                            *height = ui
                                .add(egui::Label::new(line).wrap())
                                .on_hover_text(format!("{time} UTC"))
                                .rect
                                .height();
                            self.media.line(ui, body);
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
                self.chats[i].completion = None;
            }
        });
    }
}
impl App {
    fn drain_updates(&mut self, ctx: &egui::Context) {
        for i in 0..128 {
            let Some(s) = self.session.as_mut() else {
                break;
            };
            match s.updates.try_recv() {
                Ok(e) => {
                    self.update_event(e);
                    if i == 127 {
                        ctx.request_repaint();
                    }
                }
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                    self.update_event(Update::End("Connection closed.".into()));
                    break;
                }
                Err(_) => break,
            }
        }
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        #[cfg(unix)]
        if ctx.input(|i| i.viewport().close_requested())
            && let Some(tray) = &self.desktop
        {
            tray.close_window(ctx);
        }
        self.drain_updates(ctx);
        let room = self
            .selected
            .and_then(|i| self.chats.get(i))
            .map(|c| c.jid.as_str());
        self.media.begin(ctx, room);
        {
            egui::TopBottomPanel::top("buffer controls")
                .frame(
                    egui::Frame::new()
                        .fill(ctx.style().visuals.panel_fill)
                        .inner_margin(9),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if self.online
                            && ui
                                .selectable_label(!self.channels_hidden, "Channels")
                                .clicked()
                        {
                            self.channels_hidden = !self.channels_hidden;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Settings").clicked() {
                                self.settings_open = true;
                            }
                            if self.online
                                && self.selected.is_some_and(|i| self.chats[i].room)
                                && ui.selectable_label(!self.nicks_hidden, "Members").clicked()
                            {
                                self.nicks_hidden = !self.nicks_hidden;
                            }
                        });
                    });
                });
        }
        if !self.online || !self.channels_hidden {
            egui::SidePanel::left("rail")
                .exact_width(190.)
                .frame(
                    egui::Frame::new()
                        .fill(ctx.style().visuals.faint_bg_color)
                        .inner_margin(12),
                )
                .show(ctx, |ui| self.sidebar(ui));
        }
        if self.online
            && !self.nicks_hidden
            && let Some(c) = self.selected.map(|i| &self.chats[i]).filter(|c| c.room)
        {
            let mut open_member = None;
            egui::SidePanel::right("occupants")
                .exact_width(144.)
                .frame(
                    egui::Frame::new()
                        .fill(ctx.style().visuals.faint_bg_color)
                        .inner_margin(12),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong("Members");
                        caption(ui, &c.nicks.len().to_string());
                    });
                    ui.separator();
                    if c.nicks.is_empty() {
                        ui.label(
                            RichText::new("Waiting for room members...")
                                .small()
                                .color(muted(ui)),
                        );
                    }
                    egui::ScrollArea::vertical().id_salt(&c.jid).show_rows(
                        ui,
                        19.,
                        c.nicks.len(),
                        |ui, rows| {
                            for nick in c.nicks.iter().skip(rows.start).take(rows.len()) {
                                ui.horizontal(|ui| {
                                    let (dot, _) = ui.allocate_exact_size(
                                        egui::vec2(8., 16.),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().circle_filled(
                                        dot.center(),
                                        3.,
                                        nick_color(ui, nick),
                                    );
                                    let row = ui
                                        .add_sized(
                                            [ui.available_width(), 19.],
                                            egui::Label::new(nick)
                                                .truncate()
                                                .sense(egui::Sense::click()),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(format!("Double-click to message {nick}"));
                                    if row.double_clicked() {
                                        open_member = c.jid.to_bare().with_resource_str(nick).ok();
                                    }
                                });
                            }
                        },
                    );
                });
            if let Some(peer) = open_member
                && let Some(i) = self.chat(peer, false)
            {
                self.selected = Some(i);
            }
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(14),
            )
            .show(ctx, |ui| {
                if !self.notice.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &self.notice);
                    ui.separator();
                }
                if (self.established || self.retry_at.is_some()) && !self.online {
                    ui.heading("Reconnecting to Jabber");
                } else if !self.online {
                    self.login(ui);
                } else if let Some(i) = self.selected {
                    self.conversation(ui, i);
                } else {
                    ui.add_space(40.);
                    ui.heading("Open a conversation");
                    ui.label("Join a room or enter a pilot's Jabber ID in the sidebar.");
                }
            });
        self.media.finish(ctx);
        self.settings(ctx);
    }
}
fn read_flag(key: &str, default: bool) -> bool {
    preference_file(key)
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(default)
}

fn save_preference(name: &str, value: &str) -> Option<()> {
    let path = preference_file(name)?;
    std::fs::create_dir_all(path.parent()?).ok()?;
    std::fs::write(path, value).ok()
}

fn main() -> eframe::Result<()> {
    let Some(instance) =
        instance::Instance::acquire().map_err(|e| eframe::Error::AppCreation(Box::new(e)))?
    else {
        return Ok(());
    };
    let _ = tokio_xmpp::rustls::crypto::ring::default_provider().install_default();
    #[cfg(target_os = "linux")]
    let mut retained: Option<session::Shared> = None;
    #[cfg(target_os = "linux")]
    let mut events =
        winit::event_loop::EventLoop::<eframe::UserEvent>::with_user_event().build()?;
    loop {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_icon(app_icon())
                .with_app_id("gewnabber")
                .with_inner_size({
                    #[cfg(target_os = "linux")]
                    {
                        desktop::window_size()
                    }
                    #[cfg(not(target_os = "linux"))]
                    {
                        [920., 620.]
                    }
                })
                .with_min_inner_size([660., 480.]),
            ..Default::default()
        };
        let create: eframe::AppCreator = Box::new(|cc| {
            #[cfg(target_os = "linux")]
            if retained.is_none() {
                instance.attach(cc)?;
            }
            #[cfg(not(target_os = "linux"))]
            instance.attach(cc)?;
            let dark = preference_file("theme")
                .and_then(|p| std::fs::read_to_string(p).ok())
                .as_deref()
                == Some("dark");
            cc.egui_ctx.set_theme(if dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            });
            for theme in [egui::Theme::Light, egui::Theme::Dark] {
                cc.egui_ctx.style_mut_of(theme, |style| {
                    let v = &mut style.visuals;
                    if theme == egui::Theme::Light {
                        v.panel_fill = Color32::WHITE;
                        v.faint_bg_color = RAIL;
                        v.override_text_color = Some(INK);
                        v.window_fill = Color32::WHITE;
                        v.extreme_bg_color = Color32::from_rgb(241, 244, 248);
                        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(230, 235, 242);
                        v.selection.bg_fill = Color32::from_rgb(212, 228, 253);
                        v.selection.stroke.color = ACCENT;
                    } else {
                        v.panel_fill = Color32::from_rgb(23, 28, 36);
                        v.faint_bg_color = Color32::from_rgb(33, 41, 52);
                        v.override_text_color = Some(Color32::from_rgb(231, 237, 245));
                        v.window_fill = v.faint_bg_color;
                        v.extreme_bg_color = Color32::from_rgb(44, 54, 68);
                        v.selection.bg_fill = Color32::from_rgb(50, 74, 105);
                    }
                    v.window_corner_radius = egui::CornerRadius::same(12);
                    for widget in [
                        &mut v.widgets.inactive,
                        &mut v.widgets.hovered,
                        &mut v.widgets.active,
                    ] {
                        widget.corner_radius = egui::CornerRadius::same(7);
                    }
                    style.spacing.item_spacing = egui::vec2(7., 5.);
                    style.spacing.button_padding = egui::vec2(8., 4.);
                });
            }
            let icon = app_icon();
            let logo = cc.egui_ctx.load_texture(
                "Gewnabber",
                egui::ColorImage::from_rgba_unmultiplied(
                    [icon.width as usize, icon.height as usize],
                    &icon.rgba,
                ),
                egui::TextureOptions::LINEAR,
            );
            #[cfg(target_os = "linux")]
            if let Some(session) = &retained {
                session.attach_window(cc, logo);
                return Ok(Box::new(session.clone()));
            }
            let mut app = App {
                #[cfg(unix)]
                desktop: Some(desktop::Tray::install(cc)),
                logo: Some(logo),
                media: media::Media::saved(),
                channel_counts: preference_file("channel-counts")
                    .and_then(|p| std::fs::read_to_string(p).ok())
                    .and_then(|value| {
                        ChannelCounts::OPTIONS
                            .into_iter()
                            .find(|mode| mode.label() == value.trim())
                    })
                    .unwrap_or_default(),
                flash_mentions: read_flag("flash-mentions", true),
                flash_topics: read_flag("flash-topics", true),
                popups: std::sync::Arc::new(network::PopupSettings {
                    director: read_flag("director-popup", false).into(),
                    room_ping: read_flag("room-ping-popup", true).into(),
                }),
                #[cfg(windows)]
                notice: if tray::install(cc) {
                    String::new()
                } else {
                    "Windows notification icon unavailable. Closing the window will quit Gewnabber."
                        .into()
                },
                show_activity: preference_file("show-join-parts")
                    .and_then(|p| std::fs::read_to_string(p).ok())
                    .as_deref()
                    == Some("true"),
                ..Default::default()
            };
            if let Some(root) = preference_file("") {
                match storage::Storage::open(&root) {
                    Ok(store) => {
                        app.log_folder_edit = store.folder.display().to_string();
                        app.storage = Some(store);
                    }
                    Err(err) => app.notice = format!("Channel storage unavailable: {err}"),
                }
            }
            match storage::Login::load() {
                Ok(Some(login)) => {
                    app.account = login.account;
                    app.password = login.password;
                    app.nick = login.nick;
                    app.host = login.host;
                    app.connect(&cc.egui_ctx);
                    // The vault already holds this login. Only new manual credentials need saving.
                    app.save_login = false;
                }
                Err(err) => app.notice = format!("Saved sign-in unavailable: {err}"),
                Ok(None) => {}
            }
            let session = session::background_app(app, &cc.egui_ctx)?;
            #[cfg(target_os = "linux")]
            {
                retained = Some(session.clone());
            }
            Ok(Box::new(session))
        });
        #[cfg(not(target_os = "linux"))]
        eframe::run_native("Gewnabber", options, create)?;
        #[cfg(target_os = "linux")]
        {
            use winit::platform::run_on_demand::EventLoopExtRunOnDemand;
            let mut window = eframe::create_native("Gewnabber", options, create, &events);
            events.run_app_on_demand(&mut window)?;
        }
        #[cfg(target_os = "linux")]
        if desktop::waiting_for_window() {
            desktop::finish_window_close(&mut events)?;
        }
        #[cfg(target_os = "linux")]
        if desktop::wait_for_open() {
            continue;
        }
        #[cfg(target_os = "linux")]
        network::disconnect();
        return Ok(());
    }
}

fn app_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../docs/icon.png"))
        .expect("valid bundled application icon")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_ping_selects_the_existing_room() {
        let mut app = App::default();
        let room: BareJid = "fleet@conference.example.org".parse().unwrap();
        let fleet = app.chat(room.clone(), true).unwrap();
        let other: BareJid = "other@conference.example.org".parse().unwrap();
        app.selected = app.chat(other, true);
        app.update_event(Update::Line(
            room.into(),
            LineSource::RoomPing,
            "Scout".into(),
            "!bping all form up".into(),
        ));
        assert_eq!(app.selected, Some(fleet));
        assert_eq!(app.chats.len(), 2);
        assert!(app.chats[fleet].nicks.contains("Scout"));
        assert_eq!(app.chats[fleet].lines.len(), 1);
    }

    #[test]
    fn mentions_count_live_messages_and_topics_ignore_join_state() {
        let mut app = App {
            nick: "Blue Bee".into(),
            account: "pilot@example.org".into(),
            flash_topics: true,
            ..Default::default()
        };
        let room: BareJid = "room@conference.example.org".parse().unwrap();
        let idx = app.chat(room.clone(), true).unwrap();
        for (source, sender, body) in [
            (LineSource::Room, "X", "pilot"),
            (LineSource::LiveOccupant, "Blue Bee", "pilot"),
            (LineSource::LiveOccupant, "X", "copilot pilot_two"),
            (LineSource::LiveOccupant, "X", "@PILOT, &pilot"),
            (LineSource::LiveOccupant, "X", "hey Blue Bee!"),
        ] {
            app.update_event(Update::Line(
                room.clone().into(),
                source,
                sender.into(),
                body.into(),
            ));
        }
        assert_eq!(app.chats[idx].mentions, 2);
        for (topic, live) in [("first", true), ("old", false), ("old", true)] {
            app.update_event(Update::Topic(room.clone(), topic.into(), live));
            assert!(!app.chats[idx].topic_alert);
        }
        app.update_event(Update::Topic(room, "new".into(), true));
        assert!(app.chats[idx].topic_alert);
    }

    #[test]
    fn channel_badges_filter_independent_counts() {
        let mut app = App {
            nick: "Pilot".into(),
            ..Default::default()
        };
        let room = address("fleet", "conference.example.org").unwrap();
        let i = app.chat(room.clone(), true).unwrap();
        for (source, sender, text) in [
            (LineSource::RoomHistory(None), "Other", "Pilot?"),
            (LineSource::LiveOccupant, "Pilot", "my echo"),
            (LineSource::LiveOccupant, "Other", "evening"),
            (LineSource::LiveOccupant, "Other", "@Pilot"),
        ] {
            app.update_event(Update::Line(
                room.clone().into(),
                source,
                sender.into(),
                text.into(),
            ));
        }
        let c = &app.chats[i];
        assert_eq!(c.sidebar_label(ChannelCounts::default()), "#fleet  @1");
        assert_eq!(c.sidebar_label(ChannelCounts::Messages), "#fleet  (2)");
        assert_eq!(c.sidebar_label(ChannelCounts::Both), "#fleet  (2)  @1");
        let dm = app
            .chat(address("other", "example.org").unwrap(), false)
            .unwrap();
        app.chats[dm].unread = 1;
        assert_eq!(
            app.chats[dm].sidebar_label(ChannelCounts::Mentions),
            "@other  (1)"
        );
    }

    #[test]
    fn tab_cycles_the_typed_prefix_and_wraps_with_a_live_roster() {
        let mut nicks = BTreeSet::from(["Sable".into(), "Shimmer".into(), "shiro".into()]);
        let mut cycle = None;
        let mut draft = "s".to_owned();
        let mut tab = |draft: &mut String, nicks: &BTreeSet<String>| {
            complete_nick(draft, draft.chars().count(), nicks, &mut cycle).unwrap();
            draft.clone()
        };
        for expected in ["Sable: ", "Shimmer: ", "shiro: ", "Sable: "] {
            assert_eq!(tab(&mut draft, &nicks), expected);
        }
        draft = "sHi".into();
        for expected in ["Shimmer: ", "shiro: ", "Shimmer: "] {
            assert_eq!(tab(&mut draft, &nicks), expected);
        }
        nicks.remove("Shimmer");
        assert_eq!(tab(&mut draft, &nicks), "shiro: ");
    }

    #[test]
    fn tab_completes_unicode_at_caret_and_preserves_following_message() {
        let nicks = BTreeSet::from(["Éclair".into()]);
        let mut draft = "hey &éC: welcome".to_owned();
        assert_eq!(complete_nick(&mut draft, 7, &nicks, &mut None), Some(12));
        assert_eq!(draft, "hey Éclair: welcome");
        assert_eq!(complete_nick(&mut draft, 3, &nicks, &mut None), None);
    }

    #[test]
    fn private_archives_are_opt_in_and_scrollback_is_byte_bounded() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App {
            account: "pilot@example.org".into(),
            storage: Some(storage::Storage::open(root.path()).unwrap()),
            ..Default::default()
        };
        let peer: Jid = "other@example.org".parse().unwrap();
        let dm =
            |body: String| Update::Line(peer.clone(), LineSource::Direct, "Other".into(), body);
        app.update_event(dm("before opt-in".into()));
        let key = log_key(&peer, false);
        let store = app.storage.as_mut().unwrap();
        assert!(store.tail(&app.account, &key).unwrap().0.is_empty());
        store
            .set_policy(storage::LogPolicy {
                retention: storage::Retention::Everything,
                private: true,
            })
            .unwrap();
        for n in 0..200 {
            app.update_event(dm(format!("{n} {}", "x".repeat(4000))));
        }
        assert!(app.chats[0].line_bytes <= storage::BUFFER_BYTES);
        assert!(app.chats[0].lines.len() < storage::BUFFER_LIMIT);
        app.chats.clear();
        let i = app.chat(peer, false).unwrap();
        assert!(app.chats[i].line_bytes <= storage::BUFFER_BYTES);
        assert!(app.chats[i].lines.back().unwrap().2.starts_with("199 "));
    }

    #[test]
    fn restart_rejoins_only_saved_rooms_and_restores_a_bounded_tail() {
        let root = tempfile::tempdir().unwrap();
        let account = "pilot@example.org";
        let room = "fleet@conference.example.org";
        let store = storage::Storage::open(root.path()).unwrap();
        store.set_joined(account, room, true).unwrap();
        store
            .set_joined(account, "old@conference.example.org", true)
            .unwrap();
        store
            .set_joined(account, "old@conference.example.org", false)
            .unwrap();
        store
            .set_joined("other@example.org", "private@conference.example.org", true)
            .unwrap();
        for i in 0..205 {
            store
                .append(
                    account,
                    room,
                    &("12:00".into(), Some("Pilot".into()), i.to_string()),
                )
                .unwrap();
        }
        store
            .append(
                "other@example.org",
                room,
                &("12:00".into(), None, "other account".into()),
            )
            .unwrap();
        drop(store);
        let (commands, mut queue) = tokio::sync::mpsc::channel(32);
        let (_, updates) = tokio::sync::mpsc::channel(32);
        let mut app = App {
            account: account.into(),
            nick: "Pilot".into(),
            session: Some(Session { commands, updates }),
            storage: Some(storage::Storage::open(root.path()).unwrap()),
            ..Default::default()
        };
        app.update_event(Update::Online);
        assert!(
            matches!(queue.try_recv(), Ok(Command::Join(full, Some(_))) if full.as_str() == "fleet@conference.example.org/Pilot")
        );
        assert!(queue.try_recv().is_err());
        assert_eq!(app.chats.len(), 1);
        assert_eq!(app.chats[0].lines.len(), 200);
        assert_eq!(app.chats[0].lines.front().unwrap().2, "5");
        assert_eq!(app.chats[0].lines.back().unwrap().2, "204");
        assert!(!app.chats[0].ready);
    }
    #[test]
    fn dropped_session_keeps_draft_and_rejoins_once_from_last_message() {
        let mut app = App {
            established: true,
            online: true,
            nick: "Pilot".into(),
            ..Default::default()
        };
        let room = app
            .chat(address("fleet", "conference.example.org").unwrap(), true)
            .unwrap();
        app.chats[room].draft = "half written".into();
        app.chats[room].history_since = Some(42);
        app.chats[room].ready = true;
        let before = std::time::Instant::now();
        app.update_event(Update::End("Connection closed.".into()));
        assert!(!app.online);
        assert!(app.retry_at.unwrap() >= before + std::time::Duration::from_secs(5));
        let (commands, mut outgoing) = tokio::sync::mpsc::channel(32);
        let (_tx, updates) = tokio::sync::mpsc::channel(128);
        app.session = Some(Session { commands, updates });
        app.retry_at = None;
        app.update_event(Update::Online);
        app.update_event(Update::Online);
        assert!(app.online && !app.chats[room].ready);
        assert_eq!(app.chats[room].draft, "half written");
        assert!(matches!(
            outgoing.try_recv(),
            Ok(Command::Join(_, Some(42)))
        ));
        assert!(outgoing.try_recv().is_err());
    }

    #[test]
    fn hidden_session_drains_bursts_and_rejoins_after_stream_reset() {
        let ctx = egui::Context::default();
        let (commands, mut outgoing) = tokio::sync::mpsc::channel(32);
        let (tx, updates) = tokio::sync::mpsc::channel(128);
        let mut app = App {
            online: true,
            nick: "Pilot".into(),
            session: Some(Session { commands, updates }),
            ..Default::default()
        };
        let room: BareJid = "fleet@conference.example.org".parse().unwrap();
        let index = app.chat(room, true).unwrap();
        app.chats[index].ready = true;
        app.chats[index].history_since = Some(1234);
        let _window = session::background_app(app, &ctx).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        rt.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                for _ in 0..300 {
                    tx.send(Update::Notice(String::new())).await.unwrap();
                    session::wake_session(&ctx);
                }
                tx.send(Update::Rejoin).await.unwrap();
                session::wake_session(&ctx);
                assert!(matches!(outgoing.recv().await, Some(Command::Join(full, Some(1234))) if full.as_str() == "fleet@conference.example.org/Pilot"));
            }).await.expect("hidden window must process updates without a frame");
        });
    }

    #[test]
    fn settings_text_rasterizes_at_the_current_monitor_scale() {
        let ctx = egui::Context::default();
        let mut app = App {
            settings_open: true,
            ..Default::default()
        };
        for scale in [1.0, 1.5, 2.0, 1.0] {
            let mut input = egui::RawInput::default();
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            let _ = ctx.run(input.clone(), |ctx| app.settings(ctx));
            let frame = ctx.run(input, |ctx| app.settings(ctx));
            assert_eq!(frame.pixels_per_point, scale);
            let title = frame
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.job.text == "Appearance" => Some(&t.galley),
                    _ => None,
                })
                .expect("Settings should render its appearance controls");
            assert_eq!(title.pixels_per_point, scale);
            ctx.fonts(|fonts| {
                assert!(
                    fonts
                        .image()
                        .pixels
                        .iter()
                        .any(|pixel| (1..255).contains(&pixel.a()))
                )
            });
        }
    }

    #[test]
    fn short_messages_render_as_one_row_in_a_narrow_buffer() {
        let ctx = egui::Context::default();
        let mut app = App::default();
        let room = address("elysium", "conference.goonfleet.com").unwrap();
        app.selected = app.chat(room.clone(), true);
        app.update_event(Update::Line(
            room.into(),
            LineSource::LiveOccupant,
            "Pilot".into(),
            "Hello fleet".into(),
        ));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(300., 400.),
            )),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.conversation(ui, 0));
        });
        let transcript = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.job.text.contains("Hello fleet") => {
                    Some(&t.galley)
                }
                _ => None,
            })
            .expect("message is visible in the transcript");
        assert!(transcript.job.text.contains("Pilot"));
        assert_eq!(transcript.rows.len(), 1);
        let text_center = |label: &str| {
            output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.job.text == label => {
                        Some(t.pos.y + t.galley.size().y / 2.)
                    }
                    _ => None,
                })
                .unwrap()
        };
        assert!((text_center("Write a message...") - text_center("Send")).abs() <= 1.);
    }

    #[test]
    fn private_replies_stay_with_the_selected_occupant() {
        let mut app = App::default();
        let room: BareJid = "fleet@conference.example.org".parse().unwrap();
        app.chat(room.clone(), true);
        let pilot: Jid = room.with_resource_str("Pilot One").unwrap().into();
        let i = app.chat(pilot.clone(), false).unwrap();
        app.update_event(Update::Line(
            pilot.clone(),
            LineSource::Private,
            "You".into(),
            "hello".into(),
        ));
        app.update_event(Update::Line(
            pilot,
            LineSource::Direct,
            "fleet".into(),
            "reply".into(),
        ));
        app.update_event(Update::Line(
            "pilot@example.org/mobile".parse().unwrap(),
            LineSource::Direct,
            "pilot".into(),
            "ordinary DM".into(),
        ));
        assert_eq!(app.chats[i].label(), "@Pilot One");
        assert_eq!(app.chats[i].lines.len(), 2);
        assert_eq!(app.chats[i].lines[1].1.as_deref(), Some("Pilot One"));
        assert_eq!(app.chats[2].jid.as_str(), "pilot@example.org");
        assert!(app.chats[0].lines.is_empty());
    }

    #[test]
    fn room_roster_tracks_presence_even_when_hidden() {
        let mut app = App {
            nicks_hidden: true,
            ..Default::default()
        };
        let room = address("elysium", "conference.goonfleet.com").unwrap();
        app.chat(room.clone(), true);
        let presence = |nick: &str, present: bool, own: bool| Update::Presence {
            room: room.clone(),
            nick: Some(nick.into()),
            present,
            own,
        };
        app.update_event(presence("Guest", true, false));
        app.update_event(presence("Guest", true, false));
        assert!(!app.chats[0].ready);
        assert_eq!(app.chats[0].nicks.len(), 1);
        app.update_event(presence("Me", true, true));
        app.update_event(presence("Guest", false, false));
        assert!(app.chats[0].ready);
        assert_eq!(app.chats[0].nicks.len(), 1);
        assert!(app.chats[0].nicks.contains("Me"));
        app.update_event(presence("Me", false, true));
        assert!(app.chats[0].nicks.is_empty());
    }

    #[test]
    fn roster_snapshot_respects_parts_and_live_senders() {
        let mut app = App::default();
        let room = address("elysium", "conference.goonfleet.com").unwrap();
        app.chat(room.clone(), true);
        app.chats[0].pending_roster = Some(("occupants-1".into(), BTreeSet::new()));
        app.update_event(Update::Presence {
            room: room.clone(),
            nick: Some("Departed".into()),
            present: false,
            own: false,
        });
        app.update_event(Update::Roster(
            room.clone(),
            "occupants-1".into(),
            vec!["Quiet".into(), "Departed".into()],
        ));
        app.update_event(Update::Line(
            room.clone().into(),
            LineSource::Room,
            "Yesterday".into(),
            "Earlier".into(),
        ));
        app.update_event(Update::Line(
            room.into(),
            LineSource::LiveOccupant,
            "Speaker".into(),
            "Hello".into(),
        ));
        assert_eq!(
            app.chats[0].nicks,
            BTreeSet::from(["Quiet".into(), "Speaker".into()])
        );
    }

    #[test]
    fn join_part_filter_skips_initial_roster_and_duplicate_presence() {
        let mut app = App::default();
        let room = address("elysium", "conference.goonfleet.com").unwrap();
        app.chat(room.clone(), true);
        let presence = |name: &str, present, own| Update::Presence {
            room: room.clone(),
            nick: Some(name.into()),
            present,
            own,
        };
        app.update_event(presence("Me", true, true));
        app.update_event(presence("Quiet", true, false));
        assert!(app.chats[0].lines.is_empty());
        app.show_activity = true;
        app.update_event(presence("Quiet", true, false));
        app.update_event(presence("Visitor", true, false));
        app.update_event(presence("Visitor", false, false));
        assert_eq!(app.chats[0].lines.len(), 2);
        assert_eq!(app.chats[0].lines[1].2, "Visitor left");
    }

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
    fn replayed_room_history_is_not_appended_twice() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App {
            account: "pilot@example.org".into(),
            storage: Some(storage::Storage::open(root.path()).unwrap()),
            ..Default::default()
        };
        let jid = address("fleet", "conference.example.org").unwrap();
        let i = app.chat(jid.clone(), true).unwrap();
        let line = |source, body: &str| {
            Update::Line(jid.clone().into(), source, "Other".into(), body.into())
        };
        let old = |at| LineSource::RoomHistory(Some(at));
        // The same history arrives again on every rejoin of a quiet room.
        for _ in 0..3 {
            app.update_event(line(old(1_000), "form up"));
            app.update_event(line(old(2_000), "form up"));
        }
        assert_eq!(app.chats[i].lines.len(), 2);
        assert_eq!(app.chats[i].history_since, Some(2_000));
        // A line received live comes back as history when clocks disagree.
        let now = chrono::Utc::now().timestamp_millis();
        app.update_event(line(LineSource::LiveOccupant, "undock"));
        app.update_event(line(old(now + 3_000), "undock"));
        assert_eq!(app.chats[i].lines.len(), 3);
        app.update_event(line(old(now + 10 * REPLAY_SKEW_MS), "undock"));
        assert_eq!(app.chats[i].lines.len(), 4);
        // Stamps survive a restart, so the archive is not doubled either.
        app.chats.clear();
        let i = app.chat(jid.clone(), true).unwrap();
        assert_eq!(app.chats[i].lines.len(), 4);
        app.update_event(line(old(2_000), "form up"));
        app.update_event(line(old(now + 10 * REPLAY_SKEW_MS), "undock"));
        assert_eq!(app.chats[i].lines.len(), 4);
    }

    #[test]
    fn scrollback_evicts_oldest_and_late_room_echo_does_not_reopen() {
        let mut app = App::default();
        let jid = address("elysium", "conference.goonfleet.com").unwrap();
        app.chat(jid.clone(), true);
        for n in 0..205 {
            app.update_event(Update::Line(
                jid.clone().into(),
                LineSource::Room,
                "Pilot".into(),
                n.to_string(),
            ));
        }
        assert_eq!(app.chats[0].lines.len(), 200);
        assert_eq!(app.chats[0].lines[0].2, "5");
        app.chats.clear();
        app.update_event(Update::Line(
            jid.into(),
            LineSource::Room,
            "Pilot".into(),
            "late echo".into(),
        ));
        assert!(app.chats.is_empty());
    }
}
