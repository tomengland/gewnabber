cask "gewnabber" do
  version "0.5.0"
  sha256 "4666582c28ff32baaa1845f8828c50675fa0930a7ed890a4c2e768a43d1c98c3"

  url "https://github.com/tomengland/gewnabber/releases/download/v#{version}/gewnabber-macos-arm64.zip"
  name "Gewnabber"
  desc "IRC-style Jabber client for Goonfleet"
  homepage "https://tomengland.github.io/gewnabber/"

  depends_on arch: :arm64

  app "Gewnabber.app"
end
