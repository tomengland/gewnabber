cask "gewnabber" do
  version "0.7.5"
  sha256 "bed22bf328cf593ce11700e7cc7a64cdc58f2f72e691d8c17981bccc2a3b02bb"

  url "https://github.com/tomengland/gewnabber/releases/download/v#{version}/gewnabber-macos-arm64.zip"
  name "Gewnabber"
  desc "IRC-style Jabber client for Goonfleet"
  homepage "https://tomengland.github.io/gewnabber/"

  depends_on arch: :arm64

  app "Gewnabber.app"
end
