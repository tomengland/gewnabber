cask "gewnabber" do
  version "0.7.6"
  sha256 "a1d40e9c02c9fa37ec96740ae4869615d1010b9a40f6a5ab3c4bc91d32f47043"

  url "https://github.com/tomengland/gewnabber/releases/download/v#{version}/gewnabber-macos-arm64.zip"
  name "Gewnabber"
  desc "IRC-style Jabber client for Goonfleet"
  homepage "https://tomengland.github.io/gewnabber/"

  depends_on arch: :arm64

  app "Gewnabber.app"
end
