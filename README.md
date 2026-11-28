# Gewnabber

Gewnabber is a lightweight desktop Jabber client for Goonfleet, inspired by XMPBee. Follow fleet rooms in a compact IRC-style transcript, see who's in the room, and double-click a pilot's nick to start a private conversation.

**[Download for Windows, macOS or Linux](https://github.com/tomengland/gewnabber/releases/latest)** · [Project site](https://tomengland.github.io/gewnabber/)

[![Gewnabber showing an example fleet room with a channel topic, inline messages and a member list](docs/room.png)](docs/room.png)

*Example conversation with fictional pilots. Select the image to view it at full resolution.*

## Join your first room

1. Download the release asset for your operating system, unpack it, and open Gewnabber.
2. Sign in with your pilot name or full Jabber ID and password. A short account name expands to `pilot@goonfleet.com`.
3. Under **New conversation**, choose **Room**, enter a name such as `elysium`, and select **Join room**. You can also enter a full room address such as `elysium@conference.goonfleet.com`.
4. Once the server confirms membership, type in the composer and press **Enter**. Room messages appear when the server echoes them back. Timestamps show the receipt time in UTC.

Gewnabber discovers the server using DNS and connects with STARTTLS and certificate verification. Under **Connection options** you can set a connect hostname on port 5222 and a room nickname.

## Make the room yours

- Click **Channels** or **Members** to collapse either sidebar. Click **Channel topic** to fold the room subject.
- Double-click a nick in **Members** to open a private room conversation. To message someone by Jabber ID, choose **Direct message** under **New conversation**.
- Open **Settings** to choose **Light** or **Dark** and decide whether to show joins and parts. Joins and parts start hidden. Preferences are saved on your device.
- On Windows, closing the window keeps Gewnabber connected in the notification area by the clock. Click its icon to reopen it, or right-click and select **Quit Gewnabber** to exit.

## Build from source

Install stable Rust. Windows builds use the MSVC C++ build tools and Windows SDK. Linux requires an X11 or Wayland desktop and OpenGL drivers. macOS builds require the Xcode Command Line Tools.

```sh
cargo run --release --locked
```

To check formatting and run the tests:

```sh
cargo fmt --check
cargo test --release --locked
```

Gewnabber uses Rust, egui, OpenGL and tokio-xmpp. It keeps one account in memory, with up to 32 conversations and 200 messages per conversation. Credentials, drafts and history stay in memory. Sign in again after a disconnect.

Distributed under [GPL-3.0-only](LICENSE).
