cask "gewnabber" do
  version "0.5.2"
  sha256 "6f249d018635a1114444033cb8ef258d1c001cb5e2f1a1250e3520986466ffea"

  url "https://github.com/tomengland/gewnabber/releases/download/v#{version}/gewnabber-macos-arm64.zip"
  name "Gewnabber"
  desc "IRC-style Jabber client for Goonfleet"
  homepage "https://tomengland.github.io/gewnabber/"

  depends_on arch: :arm64

  app "Gewnabber.app"
end
