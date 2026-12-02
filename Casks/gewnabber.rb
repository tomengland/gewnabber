cask "gewnabber" do
  version "0.7.8"
  sha256 "6219de20c1eee771f2313a24d5cdca9eed0a9b10b55583d0612439491de97c6b"

  url "https://github.com/tomengland/gewnabber/releases/download/v#{version}/gewnabber-macos-arm64.zip"
  name "Gewnabber"
  desc "IRC-style Jabber client for Goonfleet"
  homepage "https://tomengland.github.io/gewnabber/"

  depends_on arch: :arm64

  app "Gewnabber.app"
end
