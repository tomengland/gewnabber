# Gewnabber

Gewnabber is a lightweight desktop Jabber client for Goonfleet, inspired by XMPBee. Follow fleet rooms in a compact IRC-style transcript, see who's in the room, and double-click a pilot's nick to start a private conversation.

**[Download for Windows, macOS or Linux](https://github.com/tomengland/gewnabber/releases/latest)** · [Project site](https://tomengland.github.io/gewnabber/)

[![Gewnabber showing an example fleet room with a channel topic, inline messages and a member list](docs/room.png)](docs/room.png)

*Example conversation with fictional pilots. Select the image to view it at full resolution.*

## Install on Ubuntu

For an amd64 Ubuntu Desktop VM, add the Gewnabber archive key and APT source once:

```sh
sudo install -d -m 0755 /etc/apt/keyrings
sudo curl -fsSL https://tomengland.github.io/gewnabber/gewnabber-archive-keyring.asc -o /etc/apt/keyrings/gewnabber.asc
sudo curl -fsSL https://tomengland.github.io/gewnabber/gewnabber.sources -o /etc/apt/sources.list.d/gewnabber.sources
sudo apt update
sudo apt install gewnabber
```

Room mentions and topic changes can flash the conversation outline. Click the conversation to acknowledge its alerts and clear the mention count. In a room, type the first letters of a nickname and press Tab to address that person. Under Settings, enable **Bring directorbot messages to the front** to restore the window and open incoming private pings from directorbot on your account domain.

Launch **Gewnabber** from Applications or run `gewnabber` in a desktop terminal. Future releases arrive through normal APT upgrades. The archive key fingerprint is `8829 7F6B 0356 C681 EBD9 33AC EED3 EC8B 119A 1EAB`. For a one-time installation, download the amd64 `.deb` from Releases and run `sudo apt install ./gewnabber_0.5.0_amd64.deb` from the download directory.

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
- Launching Gewnabber again brings your existing session back, including when its window is minimized or hidden in the Windows notification area.

## Pick up where you left off

**Sign in automatically on this device** is enabled by default. After your first successful sign-in, Gewnabber saves the login in Windows Credential Manager, macOS Keychain, or the Linux desktop's Secret Service. **Sign out** removes the saved login. Leaving the checkbox clear uses manual sign-in.

After sign-in, Gewnabber rejoins your saved rooms and loads the most recent 200 logged lines per room. **Leave room** removes a room from the next startup. Room logs are stored in `channels.sqlite3`. To also archive ordinary DMs and private room conversations, enable **Include direct and private messages**. Drafts stay in memory.

**Settings → Conversation logs** lets you turn logging off, keep 2,000 or 5,000 lines per conversation, or keep everything on disk. Fresh installs default to 2,000 room lines. Existing installations retain unlimited room history until you choose a cap. Applying a cap removes older records in the current archive. Turning logging off stops both writes and history restoration and preserves the archive. You can also change the log folder. The defaults are `%APPDATA%\Gewnabber\logs` on Windows, `~/Library/Application Support/Gewnabber/logs` on macOS, and `$XDG_CONFIG_HOME/Gewnabber/logs` (usually `~/.config/Gewnabber/logs`) on Linux. Changing folders directs new logs there. Existing archives stay in their original folder.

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

Gewnabber uses Rust, egui, OpenGL and tokio-xmpp. It keeps up to 32 open conversations and 200 lines per conversation in memory, with a 64 KiB text-and-record budget per buffer. SQLite reads only the newest records needed for the live transcript. Linux builds require the D-Bus development package (for example, `libdbus-1-dev` on Ubuntu).

Distributed under [GPL-3.0-only](LICENSE).

The bee icon is the Goonswarm Federation alliance emblem from the [EVE Online image service](https://images.evetech.net/alliances/1354830081/logo?size=512).
