cask "gewnabber" do
  version "0.5.1"
  sha256 "f3aa287fdaac704312f175ad7d12c0b58ef6317fb279446310c8b2f87d5bb098"

  url "https://github.com/tomengland/gewnabber/releases/download/v#{version}/gewnabber-macos-arm64.zip"
  name "Gewnabber"
  desc "IRC-style Jabber client for Goonfleet"
  homepage "https://tomengland.github.io/gewnabber/"

  depends_on arch: :arm64

  app "Gewnabber.app"
end
