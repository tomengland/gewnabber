cask "gewnabber" do
  version "0.7.0"
  sha256 "53ade93273190881ebdeece6d249b21748dac8bdd3cb9e61aa2b3d9db77632e4"

  url "https://github.com/tomengland/gewnabber/releases/download/v#{version}/gewnabber-macos-arm64.zip"
  name "Gewnabber"
  desc "IRC-style Jabber client for Goonfleet"
  homepage "https://tomengland.github.io/gewnabber/"

  depends_on arch: :arm64

  app "Gewnabber.app"
end
