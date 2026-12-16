cask "activity-manager" do
  arch arm: "arm64", intel: "x86_64"

  version "1.0.0"
  sha256 arm:   "84b4667d45c421d7c5e4d1943568a185647ae00dec3ef7963c80fa11b8b48a5c",
         intel: "3607917940d356a695f5159914b1ad4d07ea555adfc652705090612873f2ee57"

  url "https://github.com/ariqpradipa/activity-manager/releases/download/v#{version}/Activity-Manager-#{version}-macos-#{arch}.dmg"
  name "Activity Manager"
  desc "Native GPU-accelerated system monitor"
  homepage "https://github.com/ariqpradipa/activity-manager"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on macos: :monterey

  app "Activity Manager.app"

  zap trash: "~/Library/Application Support/Activity Manager"

  caveats <<~EOS
    Activity Manager releases are built transparently by GitHub Actions with
    SHA-256 checksums and SLSA build provenance attestations, and are currently
    ad-hoc signed (not yet Apple-notarized).

    On first launch, macOS Gatekeeper may ask you to allow the app once:
      System Settings → Privacy & Security → Open Anyway
  EOS
end
