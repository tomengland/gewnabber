cask "gewnabber" do
  version "0.7.3"
  sha256 "fa8c056fc2a5d320385b8be8947cc3cee5eb2e7b8d5ed064c106fa9ae834ebab"

  url "https://github.com/tomengland/gewnabber/releases/download/v#{version}/gewnabber-macos-arm64.zip"
  name "Gewnabber"
  desc "IRC-style Jabber client for Goonfleet"
  homepage "https://tomengland.github.io/gewnabber/"

  depends_on arch: :arm64

  app "Gewnabber.app"
end
