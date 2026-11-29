cask "gewnabber" do
  version "0.6.0"
  sha256 "13f98c929820521fb1944973fc80811d0b1c626f45c497da8a058f189f221867"

  url "https://github.com/tomengland/gewnabber/releases/download/v#{version}/gewnabber-macos-arm64.zip"
  name "Gewnabber"
  desc "IRC-style Jabber client for Goonfleet"
  homepage "https://tomengland.github.io/gewnabber/"

  depends_on arch: :arm64

  app "Gewnabber.app"
end
