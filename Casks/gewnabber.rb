cask "gewnabber" do
  version "0.7.1"
  sha256 "1884409893b978e12e49b0929cd5a740d9781722b73a0411f9f2f10e700ce875"

  url "https://github.com/tomengland/gewnabber/releases/download/v#{version}/gewnabber-macos-arm64.zip"
  name "Gewnabber"
  desc "IRC-style Jabber client for Goonfleet"
  homepage "https://tomengland.github.io/gewnabber/"

  depends_on arch: :arm64

  app "Gewnabber.app"
end
