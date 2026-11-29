cask "gewnabber" do
  version "0.7.2"
  sha256 "171487beb31162d12f81c3dc9f5c210a0238cf317e0a19fecfb621317347852a"

  url "https://github.com/tomengland/gewnabber/releases/download/v#{version}/gewnabber-macos-arm64.zip"
  name "Gewnabber"
  desc "IRC-style Jabber client for Goonfleet"
  homepage "https://tomengland.github.io/gewnabber/"

  depends_on arch: :arm64

  app "Gewnabber.app"
end
