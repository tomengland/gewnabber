use eframe::egui;
use futures_util::StreamExt;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_xmpp::{
    Client, Event, Stanza,
    connect::{DnsConfig, ServerConnector, StartTlsServerConnector},
    jid::{BareJid, FullJid, Jid},
    parsers::{
        disco::{DiscoItemsQuery, DiscoItemsResult},
        iq::Iq,
        message::{Message, MessageType},
        muc::{Muc, MucUser, muc::History},
        presence::{Presence, Type},
    },
};

pub enum Command {
    Join(FullJid, Option<i64>),
    Roster(BareJid, String),
    Leave(FullJid),
    Send(Jid, bool, String),
}

#[derive(PartialEq, Eq)]
pub enum LineSource {
    Direct,
    DirectorPing,
    RoomPing,
    Private,
    Room,
    LiveOccupant,
    /// Replayed on join; carries the server's delay stamp in milliseconds.
    RoomHistory(Option<i64>),
}

#[derive(Default)]
pub struct PopupSettings {
    pub director: std::sync::atomic::AtomicBool,
    pub room_ping: std::sync::atomic::AtomicBool,
}

pub enum Update {
    Online,
    Rejoin,
    Retry(String),
    End(String),
    Presence {
        room: BareJid,
        nick: Option<String>,
        present: bool,
        own: bool,
    },
    Line(Jid, LineSource, String, String),
    Topic(BareJid, String, bool),
    Roster(BareJid, String, Vec<String>),
    Notice(String),
}

pub struct Session {
    pub commands: mpsc::Sender<Command>,
    pub updates: mpsc::Receiver<Update>,
}

struct Feed(mpsc::Sender<Update>, egui::Context);
impl Feed {
    async fn post(&self, event: Update) {
        if self.0.send(event).await.is_ok() {
            crate::session::wake_session(&self.1);
            self.1.request_repaint();
        }
    }
}

struct Shutdown {
    stop: tokio::sync::oneshot::Sender<()>,
    done: std::sync::mpsc::Receiver<()>,
}

static SHUTDOWN: std::sync::Mutex<Option<Shutdown>> = std::sync::Mutex::new(None);

// Client normally retries failed transport connections internally with exponential
// backoff. Surface the first failure so the session owns the retry timer.
#[derive(Debug, Clone)]
struct Transport {
    connector: StartTlsServerConnector,
    failed: mpsc::Sender<String>,
    online: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl ServerConnector for Transport {
    type Stream = <StartTlsServerConnector as ServerConnector>::Stream;

    async fn connect(
        &self,
        jid: &Jid,
        ns: &'static str,
        timeouts: tokio_xmpp::xmlstream::Timeouts,
    ) -> Result<
        (
            tokio_xmpp::xmlstream::PendingFeaturesRecv<Self::Stream>,
            sasl::common::ChannelBinding,
        ),
        tokio_xmpp::Error,
    > {
        if self.online.load(std::sync::atomic::Ordering::Relaxed) {
            let _ = self
                .failed
                .try_send("The Jabber connection was interrupted.".into());
            return std::future::pending().await;
        }
        let result = self.connector.connect(jid, ns, timeouts).await;
        if let Err(err) = &result {
            let _ = self.failed.try_send(err.to_string());
        }
        result
    }
}

pub fn disconnect() {
    let current = SHUTDOWN.lock().unwrap().take();
    if let Some(session) = current {
        let _ = session.stop.send(());
        let _ = session.done.recv_timeout(Duration::from_secs(3));
    }
}

pub fn start(
    jid: BareJid,
    password: String,
    host: String,
    ctx: egui::Context,
    nick: String,
    popups: std::sync::Arc<PopupSettings>,
) -> Session {
    let (commands, rx) = mpsc::channel(32);
    let (tx, updates) = mpsc::channel(128);
    let (stop, stopping) = tokio::sync::oneshot::channel();
    let (finished, done) = std::sync::mpsc::channel();
    *SHUTDOWN.lock().unwrap() = Some(Shutdown { stop, done });
    std::thread::spawn(move || {
        let feed = Feed(tx, ctx);
        match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt.block_on(async {
                let dns = if host.is_empty() {
                    DnsConfig::srv_default_client(jid.domain().as_ref())
                } else {
                    DnsConfig::NoSrv {
                        host,
                        port: 5222,
                        resolver: None,
                    }
                };
                let bot = format!("directorbot@{}", jid.domain());
                let (failed, mut failures) = mpsc::channel(1);
                let online = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                let transport = Transport {
                    connector: dns.into(),
                    failed,
                    online: online.clone(),
                };
                let mut client =
                    Client::new_with_connector(jid, password, transport, Default::default());
                let result = tokio::select! {
                    biased;
                    _ = stopping => Ok(()),
                    Some(reason) = failures.recv() => {
                        feed.post(Update::Retry(reason)).await;
                        return;
                    }
                    result = run(&mut client, rx, &feed, &bot, &nick, &popups, &online) => result,
                };
                if let Err(reason) = result {
                    feed.post(Update::End(reason)).await;
                } else if client.bound_jid().is_some() {
                    let _ = tokio::time::timeout(
                        Duration::from_secs(1),
                        client.send_stanza(Presence::unavailable().into()),
                    )
                    .await;
                    let _ = tokio::time::timeout(Duration::from_secs(1), client.send_end()).await;
                }
            }),
            Err(err) => {
                let _ = feed.0.blocking_send(Update::End(err.to_string()));
                crate::session::wake_session(&feed.1);
                feed.1.request_repaint();
            }
        }
        let _ = finished.send(());
    });
    Session { commands, updates }
}

async fn transmit(client: &mut Client, stanza: Stanza) -> Result<(), String> {
    tokio::time::timeout(Duration::from_secs(20), client.send_stanza(stanza))
        .await
        .map_err(|_| "Sending timed out.".to_owned())?
        .map(|_| ())
        .map_err(|e| e.to_string())
}

async fn run(
    client: &mut Client,
    mut rx: mpsc::Receiver<Command>,
    feed: &Feed,
    bot: &str,
    nick: &str,
    popups: &PopupSettings,
    connected: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    let mut online = false;
    let deadline = tokio::time::sleep(Duration::from_secs(35));
    tokio::pin!(deadline);
    let idle = Duration::from_secs(60);
    let mut probing = false;
    let mut probe_id = 0u64;
    // Monotonic timers can pause during suspend. Check wall time as well so a
    // half-open laptop connection gets probed promptly after resume.
    let mut wake_check = tokio::time::interval(Duration::from_secs(5));
    wake_check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last_check = std::time::SystemTime::now();
    loop {
        tokio::select! {
            _ = wake_check.tick() => {
                let now = std::time::SystemTime::now();
                if online && now.duration_since(last_check).unwrap_or_default() > Duration::from_secs(10) {
                    deadline.as_mut().reset(tokio::time::Instant::now());
                }
                last_check = now;
            }
            _ = &mut deadline => {
                if !online { return Err("Connection timed out. Check your server and try again.".into()); }
                if probing {
                    return Err("The Jabber server stopped responding.".into());
                }
                probe_id += 1;
                transmit(client, Iq::from_get(format!("connection-{probe_id}"), tokio_xmpp::parsers::ping::Ping).into()).await?;
                probing = true;
                deadline.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(25));
            }
            cmd = rx.recv() => match cmd {
                None => return Ok(()),
                Some(Command::Join(full, since)) => {
                    let mut muc = Muc::new();
                    if let Some(stamp) = since.and_then(chrono::DateTime::from_timestamp_millis) {
                        let history = History::new().with_since(tokio_xmpp::parsers::date::DateTime(stamp.fixed_offset()));
                        muc = muc.with_history(history);
                    }
                    transmit(client, Presence::available().with_to(full).with_payload(muc).into()).await?;
                }
                Some(Command::Roster(room, id)) => transmit(client, Iq::from_get(id, DiscoItemsQuery { node: None, rsm: None }).with_to(room.into()).into()).await?,
                Some(Command::Leave(full)) => transmit(client, Presence::unavailable().with_to(full).into()).await?,
                Some(Command::Send(dest, room, body)) => {
                    let private = !room && dest.resource().is_some();
                    let msg = if room { Message::groupchat(dest.clone()) } else if private {
                        Message::chat(dest.clone()).with_payload(MucUser::new())
                    } else { Message::chat(dest.clone()) };
                    transmit(client, msg.with_body(String::new().into(), body.clone()).into()).await?;
                    if !room { feed.post(Update::Line(dest, if private { LineSource::Private } else { LineSource::Direct }, "You".into(), body)).await; }
                }
            },
            event = client.next() => {
                probing = false;
                deadline.as_mut().reset(tokio::time::Instant::now() + idle);
                match event {
                    None => return Err("The server closed the connection.".into()),
                    Some(Event::Disconnected(e)) => return Err(e.to_string()),
                    Some(Event::Online { resumed, .. }) => {
                        connected.store(true, std::sync::atomic::Ordering::Relaxed);
                        if !resumed {
                            transmit(client, Presence::available().into()).await?;
                            if online { feed.post(Update::Rejoin).await; }
                        }
                        online = true;
                        feed.post(Update::Online).await;
                    }
                    Some(Event::Stanza(Stanza::Iq(Iq::Get { from, id, payload, .. }))) if payload.is("ping", "urn:xmpp:ping") => {
                        transmit(client, Iq::Result { to: from, from: None, id, payload: None }.into()).await?;
                    }
                    Some(Event::Stanza(stanza)) => {
                        if let Stanza::Message(m) = &stanza
                            && m.type_ == MessageType::Groupchat
                            && let Some(from) = &m.from
                            && let Some((_, subject)) = m.get_best_subject(vec!["en"])
                        {
                            feed.post(Update::Topic(from.to_bare(), subject.chars().take(4096).collect(), !delayed(m))).await;
                        }
                        if let Some(update) = incoming(stanza, bot, nick, popups) {
                            if matches!(update, Update::Line(_, LineSource::DirectorPing | LineSource::RoomPing, _, _)) {
                                #[cfg(windows)]
                                crate::instance::restore_primary();
                                #[cfg(unix)]
                                crate::desktop::restore(&feed.1);
                            }
                            feed.post(update).await;
                        }
                    }
                }
            }
        }
    }
}

fn incoming(stanza: Stanza, bot: &str, nick: &str, popups: &PopupSettings) -> Option<Update> {
    use std::sync::atomic::Ordering::Relaxed;
    let activate = popups.director.load(Relaxed)
        && matches!(&stanza, Stanza::Message(m)
        if matches!(m.type_, MessageType::Chat | MessageType::Normal)
        && !delayed(m) && m.from.as_ref().is_some_and(|j| j.to_bare().as_str() == bot));
    let mut update = interpret(stanza)?;
    if activate && let Update::Line(_, source @ LineSource::Direct, _, _) = &mut update {
        *source = LineSource::DirectorPing;
    } else if let Update::Line(_, source @ LineSource::LiveOccupant, sender, body) = &mut update
        && sender.as_str() != nick
        && popups.room_ping.load(Relaxed)
    {
        let mut words = body.split_whitespace();
        if words
            .next()
            .is_some_and(|w| w.eq_ignore_ascii_case("!bping"))
            && words.next().is_some_and(|w| w.eq_ignore_ascii_case("all"))
        {
            *source = LineSource::RoomPing;
        }
    }
    Some(update)
}

fn delayed(m: &Message) -> bool {
    m.payloads
        .iter()
        .any(|el| el.is("delay", "urn:xmpp:delay") || el.is("x", "jabber:x:delay"))
}

fn delay_stamp(m: &Message) -> Option<i64> {
    m.payloads
        .iter()
        .filter(|el| el.is("delay", "urn:xmpp:delay"))
        .find_map(|el| chrono::DateTime::parse_from_rfc3339(el.attr("stamp")?).ok())
        .map(|at| at.timestamp_millis())
}

fn interpret(stanza: Stanza) -> Option<Update> {
    match stanza {
        Stanza::Iq(Iq::Result {
            from: Some(from),
            id,
            payload: Some(payload),
            ..
        }) if id.starts_with("occupants-") && from.resource().is_none() => {
            let items = DiscoItemsResult::try_from(payload).ok()?;
            let room = from.to_bare();
            let nicks = items
                .items
                .into_iter()
                .filter(|item| item.jid.to_bare() == room)
                .filter_map(|item| item.jid.resource().map(|nick| nick.to_string()))
                .collect();
            Some(Update::Roster(room, id, nicks))
        }
        Stanza::Iq(Iq::Error {
            from: Some(from),
            id,
            ..
        }) if id.starts_with("occupants-") => Some(Update::Roster(from.to_bare(), id, Vec::new())),
        Stanza::Message(m) => {
            let from = m.from.as_ref()?;
            if m.type_ == MessageType::Error {
                return Some(Update::Notice(format!("Message rejected by {from}.")));
            }
            let room = m.type_ == MessageType::Groupchat;
            let private = !room
                && from.resource().is_some()
                && m.payloads
                    .iter()
                    .any(|p| p.is("x", "http://jabber.org/protocol/muc#user"));
            let (_, body) = m.get_best_body(vec!["en"])?;
            let sender = if room || private {
                from.resource().map(|n| n.as_str()).unwrap_or("Room")
            } else {
                from.node()
                    .map(|n| n.as_str())
                    .unwrap_or(from.domain().as_str())
            };
            Some(Update::Line(
                if room {
                    from.to_bare().into()
                } else {
                    from.clone()
                },
                if private {
                    LineSource::Private
                } else if !room {
                    LineSource::Direct
                } else if delayed(&m) {
                    LineSource::RoomHistory(delay_stamp(&m))
                } else if from.resource().is_some() {
                    LineSource::LiveOccupant
                } else {
                    LineSource::Room
                },
                sender.into(),
                body.chars().take(4096).collect(),
            ))
        }
        Stanza::Presence(p) => {
            let from = p.from?;
            let own = p.payloads.iter().any(|x| {
                x.is("x", "http://jabber.org/protocol/muc#user")
                    && x.children()
                        .any(|s| s.name() == "status" && s.attr("code") == Some("110"))
            });
            if !matches!(p.type_, Type::None | Type::Unavailable | Type::Error) {
                return None;
            }
            Some(Update::Presence {
                room: from.to_bare(),
                nick: from.resource().map(|n| n.as_str().to_owned()),
                present: p.type_ == Type::None,
                own: own || p.type_ == Type::Error,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_xmpp::parsers::muc::{MucUser, user::Status};
    #[test]
    fn popup_only_for_new_direct_messages_from_the_configured_bot() {
        let bot = "directorbot@example.org";
        let mut message = Message::chat(None).with_body(String::new().into(), "ping".into());
        message.from = Some("directorbot@example.org/bridge".parse().unwrap());
        let opens = |m: Message, enabled: bool| {
            matches!(
                incoming(
                    m.into(),
                    bot,
                    "Pilot",
                    &PopupSettings {
                        director: enabled.into(),
                        ..Default::default()
                    }
                ),
                Some(Update::Line(_, LineSource::DirectorPing, _, _))
            )
        };
        assert!(opens(message.clone(), true));
        assert!(!opens(message.clone(), false));
        assert!(!opens(message.clone().with_payload(MucUser::new()), true));
        let mut old = message.clone();
        old.payloads
            .push("<delay xmlns='urn:xmpp:delay'/>".parse().unwrap());
        assert!(!opens(old, true));
        message.type_ = MessageType::Groupchat;
        assert!(!opens(message.clone(), true));
        message.type_ = MessageType::Chat;
        message.from = Some("directorbot@other.example".parse().unwrap());
        assert!(!opens(message, true));
    }
    #[test]
    fn live_bping_all_opens_the_originating_room() {
        let room: BareJid = "fleet@conference.example.org".parse().unwrap();
        let message = |body: &str| {
            let mut m = Message::groupchat(None).with_body(String::new().into(), body.into());
            m.from = Some(room.with_resource_str("Other").unwrap().into());
            m
        };
        let opens = |m: Message, nick, enabled: bool| {
            let settings = PopupSettings {
                room_ping: enabled.into(),
                ..Default::default()
            };
            matches!(incoming(m.into(), "directorbot@example.org", nick, &settings),
                Some(Update::Line(jid, LineSource::RoomPing, _, _)) if jid.as_str() == room.as_str())
        };
        assert!(opens(message("!bping all"), "Me", true));
        assert!(opens(message("  !BPING   ALL form up"), "Me", true));
        for body in ["!bping alliance", "try !bping all", "!bping"] {
            assert!(!opens(message(body), "Me", true));
        }
        assert!(!opens(message("!bping all"), "Other", true));
        assert!(!opens(message("!bping all"), "Me", false));
        let mut old = message("!bping all");
        old.payloads
            .push("<delay xmlns='urn:xmpp:delay'/>".parse().unwrap());
        assert!(!opens(old, "Me", true));
        let mut direct = message("!bping all");
        direct.type_ = MessageType::Chat;
        assert!(!opens(direct, "Me", true));
    }

    #[test]
    fn only_self_presence_confirms_room_membership() {
        let occupant: FullJid = "fleet@conference.example.org/Pilot".parse().unwrap();
        let p = Presence::available().with_from(occupant);
        assert!(
            matches!(interpret(p.clone().into()), Some(Update::Presence { nick: Some(nick), own: false, present: true, .. }) if nick == "Pilot")
        );
        let p = p.with_payload(MucUser::new().with_statuses(vec![Status::SelfPresence]));
        assert!(matches!(
            interpret(p.into()),
            Some(Update::Presence {
                own: true,
                present: true,
                ..
            })
        ));
    }
}
