# Gewnabber

A small, room-first desktop Jabber client for Goonfleet, inspired by XMPBee. Written in Rust with egui, OpenGL and tokio-xmpp. The interface runs on Windows, Linux and macOS.

## Run

Install stable Rust. Windows builds use the MSVC C++ build tools and Windows SDK. Linux requires an X11 or Wayland desktop and OpenGL drivers. macOS builds require the Xcode Command Line Tools.

    cargo run --release --locked

GitHub Actions also builds a standalone executable for each platform. Download the artifact for your operating system from a successful Desktop builds run.

## Sign in and chat

Enter your pilot name or full Jabber ID and password. A short account name expands to pilot@goonfleet.com. Gewnabber discovers the connect server using DNS and requires STARTTLS with certificate verification. Under **Connection options** you can set a connect hostname on port 5222 and a room nickname.

Select **Room**, enter a room such as elysium, and click **Join room**. Short room names use conference plus your account domain. A full room JID selects a different conference service. Sending becomes available when the server confirms membership. Select **Direct message** to open a pilot conversation. Enter sends a message. Room messages appear on server echo. Timestamps show local receipt time in UTC.

The client keeps up to 32 conversations with 200 messages each, bounds message size and network queues, and redraws on input or network activity. Credentials, drafts and history stay in memory. Sign in again after a disconnect. This first version focuses on a single account and manual room joins.

## Verify

    cargo fmt --check
    cargo test --release --locked

Distributed under GPL-3.0-only, following XMPBee.
