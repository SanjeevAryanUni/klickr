# Homebrew Cask for Klickr.
# Status: manifest ready, NOT yet submitted to homebrew-cask or a tap.
# Until then: brew install --cask ./packaging/homebrew/klickr.rb
cask "klickr" do
  version "2.2.0"
  sha256 "0fd3506fbadef46ed2df019f1b1c58c4ca035b07306b8e59aad1fbb65a1ebacd"

  url "https://github.com/SanjeevAryanUni/klickr/releases/download/v#{version}/Klickr-macOS-universal.zip"
  name "Klickr"
  desc "Velocity-sensitive mechanical keyboard acoustics"
  homepage "https://github.com/SanjeevAryanUni/klickr"

  livecheck do
    url :url
    strategy :github_latest
  end

  app "Klickr.app"

  caveats <<~EOS
    Klickr needs Accessibility and Input Monitoring permission:
      System Settings -> Privacy & Security -> Accessibility -> enable Klickr
      System Settings -> Privacy & Security -> Input Monitoring -> enable Klickr
    Current GitHub Release builds are ad-hoc signed, so macOS may require
    re-enabling those permissions after an upgrade.
  EOS

  zap trash: [
    "~/Library/Application Support/Klickr",
    "~/Library/Preferences/com.klickr.app.plist",
  ]
end
