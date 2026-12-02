# Gewnabber

A lightweight, IRC-style Jabber client for Goonfleet. Watch GIFs and read URL previews inline as the conversation moves.

## How to install

**Windows (x64)** — Download `gewnabber-windows-x86_64.zip`, extract it, and open `gewnabber.exe`. [Latest release](https://github.com/tomengland/gewnabber/releases/latest)

**macOS (Apple silicon)** — Add the project’s Homebrew tap once, then install the app.

```sh
brew tap tomengland/gewnabber https://github.com/tomengland/gewnabber
brew install --cask tomengland/gewnabber/gewnabber
```

Open **Gewnabber** from Applications. To upgrade, run `brew update` followed by `brew upgrade --cask tomengland/gewnabber/gewnabber`. The release ZIP is also available for manual installation. [Latest release](https://github.com/tomengland/gewnabber/releases/latest)

**Ubuntu 22.04 and 24.04 (amd64)** — Add the signed APT repository once. Future versions arrive through normal APT upgrades.

```sh
sudo install -d -m 0755 /etc/apt/keyrings
sudo curl -fsSL https://tomengland.github.io/gewnabber/gewnabber-archive-keyring.asc -o /etc/apt/keyrings/gewnabber.asc
sudo curl -fsSL https://tomengland.github.io/gewnabber/gewnabber.sources -o /etc/apt/sources.list.d/gewnabber.sources
sudo apt update
sudo apt install gewnabber
```

Archive key fingerprint: `8829 7F6B 0356 C681 EBD9 33AC EED3 EC8B 119A 1EAB`. For a one-time installation, download the amd64 `.deb` and run `sudo apt install ./gewnabber_*_amd64.deb` in its download directory. A standalone Linux x86_64 archive is also available. [Latest release](https://github.com/tomengland/gewnabber/releases/latest)

## How to use

1. Sign in with your pilot name or full Jabber ID and password. A short name uses `goonfleet.com`.
2. Open **New conversation → Room**, enter `elysium` or a full room address, and click **Join room**.
3. Press **Enter** to send. Type part of a nick and press **Tab** to complete it. Press **Tab** again to cycle through room members with that prefix. Double-click a name in **Members** for a private message.
4. Click a conversation to clear its alert outline and mention count. Open **Settings** to customize alerts, appearance, and logging.

[![Gewnabber’s light theme with the bee icon, an orbital animation and a linked route preview in the chat](docs/room.png)](docs/room.png)

*The screenshot shows a fictional fleet conversation.*

## Features

- **Inline GIFs and URL previews** resize with the chat pane. Link cards show the destination, title, and description. In **Settings → Inline previews**, choose **Compact**, **Standard**, or **Large**, and set GIFs and cards independently to **Automatic**, **Click to load**, or **Off**. Loading a preview contacts the destination. Only visible previews load automatically. One GIF plays at a time, and chat logs store the original message and URL.

- Inline messages with UTC timestamps, collapsible channel and member lists, and a foldable room topic.
- Channel counts default to username mentions. Choose new messages, mentions, or both in **Settings → Conversation alerts**.
- A slowly pulsing outline marks mentions and topic changes. Click the channel to clear it. Enable **Bring directorbot messages to the front** to reopen the app directly to a new directorbot DM. On Wayland the compositor decides whether to grant focus.
- When another member starts a room message with `!bping all`, Gewnabber brings that room to the front. This is enabled by default and can be turned off under **Conversation alerts**.
- Light and dark themes, HiDPI text, and optional join and part messages.
- Closing the window keeps you connected. Reopen or quit using the bee in the macOS menu bar, Windows notification area, or Linux tray. Linux desktops without a tray minimize to the task switcher. Linux and macOS also offer **Quit Gewnabber** in Settings.
- Optional automatic sign-in through the system credential store and automatic room rejoin.
- After a network loss, Gewnabber retries in the background five seconds after each failed connection attempt. It uses the current session password, preserves drafts, and rejoins open rooms. Signing out or quitting stops retries.
- Optional SQLite logs for rooms and private messages. Choose a folder and keep 2,000 lines, 5,000 lines, or everything per conversation.
- Bounded scrollback of up to 200 lines and 64 KiB per buffer, across up to 32 open conversations.

<details>
<summary>Build from source</summary>

Install stable Rust. Windows needs the MSVC build tools and Windows SDK, macOS needs the Xcode Command Line Tools, and Linux needs OpenGL, X11 or Wayland, and D-Bus development headers.

```sh
cargo run --release --locked
cargo fmt --check
cargo test --release --locked
```

</details>

Inspired by XMPBee. The bee is the Goonswarm Federation alliance emblem. [EVE Online image service](https://images.evetech.net/alliances/1354830081/logo?size=512) · [GPL-3.0-only](LICENSE)
