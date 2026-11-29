cask "gewnabber" do
  version "0.7.4"
  sha256 "6daa8fe4cfd8436a3ffa733f57d1f0230e504420160977c6a18109fc1d24aca6"

  url "https://github.com/tomengland/gewnabber/releases/download/v#{version}/gewnabber-macos-arm64.zip"
  name "Gewnabber"
  desc "IRC-style Jabber client for Goonfleet"
  homepage "https://tomengland.github.io/gewnabber/"

  depends_on arch: :arm64

  app "Gewnabber.app"
end
