# Making a release

For maintainers. You need a Mac with Apple silicon, Xcode's command line tools, the `rune` CLI (see
[README.md](README.md#build-and-run)), an Apple Developer ID Application certificate and a notary
profile in your keychain (`xcrun notarytool store-credentials`).

1. Raise `version` in the root `Cargo.toml` in a pull request of its own, with `Cargo.lock`, and
   merge it.
2. Wait until **All checks** is green for that commit on `main`. That's the full run. If a newer push
   took its place, start one by hand: Actions › CI › Run workflow.
3. Build the download. This signs it, sends it to Apple to be notarized, and checks the result, also
   that the version people have now would update to it:

   ```sh
   APPLE_SIGN_IDENTITY="Developer ID Application: …" NOTARY_PROFILE=… scripts/release-mac.sh
   ```

   The script sets the build number by itself: 200 plus the number of commits, which is always higher
   than the builds so far (0.0.2 is 153). Use a full clone. A shallow one has too few commits, and a
   build number must never go down.

4. Open `dist/mindmirror.dmg`, copy mindmirror to Applications and try it: write a note, ask an
   agent, open mindmirror › Licences, quit and open it again.
5. Make a draft release with the tag `mindmirror-<version>` on that commit. Attach both files from
   `dist/` under exactly their names: `mindmirror.dmg`, which the web page's download button and
   the app's updater get, and `mindmirror-update.json`, which tells the app there's a new version.
   Without the second one, nobody is offered the update. Say what changed in a few plain lines.
6. Download both files back from the draft and compare their SHA-256 with the ones the script printed.
7. Publish it as the latest release, not a pre-release. Then try the button on
   [the web page](https://rajparekhinc.com/mindmirror/).

## Trying an update

Do this when the updater, the signing or the scripts changed. It needs the same Mac, and nothing is
published: these builds look for updates at this Mac (`http://127.0.0.1:8765`), not at GitHub.

1. In a scratch clone of the commit to try, make two builds, the second one version up. Use two
   versions above the published one, such as 0.0.90 and 0.0.91. Each version is a commit that stays
   in the scratch clone:

   ```sh
   try() { # try <version> <folder>
     sed -i '' "s/^version = \".*\"/version = \"$1\"/" Cargo.toml
     cargo metadata --format-version 1 >/dev/null # writes Cargo.lock
     git commit -qam "Try $1"
     MM_TRY_UPDATES=1 APPLE_SIGN_IDENTITY="Developer ID Application: …" NOTARY_PROFILE=… \
       scripts/release-mac.sh "$2"
   }
   try 0.0.90 "$HOME/mm-try/old"
   try 0.0.91 "$HOME/mm-try/new"
   ```

2. Lay the second out as GitHub does, and serve it:

   ```sh
   cd "$HOME/mm-try"
   mkdir -p site/releases/latest/download site/releases/download/mindmirror-0.0.91
   cp new/mindmirror-update.json site/releases/latest/download/
   cp new/mindmirror.dmg site/releases/download/mindmirror-0.0.91/
   python3 -m http.server 8765 --bind 127.0.0.1 --directory site
   ```

3. Quit mindmirror. Put the app you use aside, and copy the one in `old/mindmirror.dmg` to
   Applications. Open it, open a note that isn't the newest and type something. Within a few seconds
   the line under the notes list says 0.0.91 is out.
4. Press Update. The app has to come back by itself as 0.0.91 (mindmirror › About), on the same note,
   with what you typed. `codesign -dvv /Applications/mindmirror.app` shows the team, and
   `~/Library/Caches/co.parekhs.mindmirror` has no `.mindmirror-update-…` folder left in it.
5. Copy the old one back and try what must not work, one at a time. The line says so, and
   `codesign -dvv` shows that the app hasn't changed:
   - change one byte in the middle of the served `mindmirror.dmg`
   - serve an ad hoc signed one, from `scripts/bundle-mac.sh`, with its size in the json
   - stop the server halfway
   - open the app from the disk image instead of Applications
   - ask an agent something long and press Update while it answers: it has to wait
6. Stop the server, put your own app back and delete the scratch clone and `~/mm-try`.

The certificate, the notary password and the profile stay on the maintainer's Mac. They never go in
the repository or in GitHub's secrets.
