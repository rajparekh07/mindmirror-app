# Making a release

For maintainers. You need a Mac with Apple silicon, Xcode's command line tools, the `rune` CLI (see
[README.md](README.md#build-and-run)), an Apple Developer ID Application certificate and a notary
profile in your keychain (`xcrun notarytool store-credentials`).

1. Raise `version` in the root `Cargo.toml` in a pull request of its own, with `Cargo.lock`, and
   merge it.
2. On a clean checkout of that commit on `main`, run the checks in
   [AGENTS.md](AGENTS.md#before-you-hand-work-back).
3. Build the download. This signs it, sends it to Apple to be notarized, and checks the result:

   ```sh
   APPLE_SIGN_IDENTITY="Developer ID Application: …" NOTARY_PROFILE=… scripts/release-mac.sh
   ```

4. Open `dist/mindmirror.dmg`, copy mindmirror to Applications and try it: write a note, ask an
   agent, open mindmirror › Licences, quit and open it again.
5. Make a draft release with the tag `mindmirror-<version>` on that commit. Attach
   `mindmirror.dmg` under exactly that name, because the web page's download button points at the
   newest release's `mindmirror.dmg`. Say what changed in a few plain lines.
6. Download the file back from the draft and compare its SHA-256 with the one the script printed.
7. Publish it as the latest release, not a pre-release. Then try the button on
   [the web page](https://rajparekhinc.com/mindmirror/).

The certificate, the notary password and the profile stay on the maintainer's Mac. They never go in
the repository or in GitHub's secrets.
