cask "gewnabber" do
  version "0.7.7"
  sha256 "42ebcf12d5117db68ca1cb7412f4d72c8ef35011d508dc9763911e1b5c860507"

  url "https://github.com/tomengland/gewnabber/releases/download/v#{version}/gewnabber-macos-arm64.zip"
  name "Gewnabber"
  desc "IRC-style Jabber client for Goonfleet"
  homepage "https://tomengland.github.io/gewnabber/"

  depends_on arch: :arm64

  app "Gewnabber.app"
end
