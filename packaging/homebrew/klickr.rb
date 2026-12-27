# Homebrew Cask for Klickr.
# Packaging snapshot. Regenerate with scripts/release_manifests.py after building.
cask "klickr" do
  version "2.4.0"
  sha256 "f48615024326cbc44197f30ed4fba92229eb1546db48b274682199d8af23256f"

  url "https://github.com/SanjeevAryanUni/klickr/releases/download/v#{version}/Klickr-macOS-universal.zip"
  name "Klickr"
  desc "Velocity-sensitive mechanical keyboard acoustics"
  homepage "https://github.com/SanjeevAryanUni/klickr"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on macos: ">= :ventura"
  app "Klickr.app"

  caveats <<~EOS
    Open the menu bar icon and click Test to preview a sound.
    For global typing, enable Klickr in System Settings > Privacy & Security >
    Input Monitoring. After an upgrade you may need to grant access again.
    Check the release notes for signing status before opening Klickr.
  EOS

  zap trash: [
    "~/Library/Application Support/Klickr",
    "~/Library/Preferences/com.klickr.app.plist",
  ]
end
