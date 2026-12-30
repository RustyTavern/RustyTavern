# AUR package: rustytavern-bin

Installs the Linux release archive (the server, the Servo window program and the docs) as `rustytavern-bin`. It follows the AUR rules for prebuilt packages: the `-bin` suffix, per-architecture sources with SHA-256 sums, `.SRCINFO` committed next to the `PKGBUILD`.

## Update for a release

The AUR repository is separate from this one (`ssh://aur@aur.archlinux.org/rustytavern-bin.git`) and only its owner can push to it. A new release is a manual, reviewed step on purpose: the AUR guidelines say automation does not replace a look at what changed (new dependencies, license).

1. Publish the GitHub release first. The archives and `.sha256` files must exist.
2. `scripts/aur-update 0.2.0` (sets `pkgver`, resets `pkgrel`, fills in the sums).
3. Check the release notes for new runtime libraries and add them to `depends`.
4. `cd packaging/aur/rustytavern-bin && makepkg --printsrcinfo > .SRCINFO`
5. Test in a clean chroot on Arch: `pkgctl build` (devtools), then `namcap PKGBUILD *.pkg.tar.zst`.
6. Copy `PKGBUILD` and `.SRCINFO` into the AUR clone, commit, `git push`.
7. Merge the same files here through a PR so this copy stays the source of truth.

A packaging-only fix (no new upstream version) bumps `pkgrel` by hand.

## First publish (owner only)

1. Create an AUR account at https://aur.archlinux.org/register and add an SSH public key under My Account.
2. Check that the name is free: https://aur.archlinux.org/packages/rustytavern-bin
3. `git clone ssh://aur@aur.archlinux.org/rustytavern-bin.git`, copy `PKGBUILD` and `.SRCINFO` in, commit, push. The first push creates the package.
4. Optionally add a `-git` or source package later; `rustytavern-bin` conflicts with `rustytavern`.

## Notes

- `rustytavern` needs only the C runtime. `fontconfig` and `zlib` are for the Servo window. `webkit2gtk-4.1` is optional: only `rustytavern-webview`, the system webview fallback, needs it. This is from 0.5.1 on; do not package an older version with this `PKGBUILD`.
- All programs go to `/usr/bin` because `rustytavern` looks for the window programs next to itself when there is no `lib` folder there. Release archives keep them in `lib/`.
- Not packaged yet: a desktop entry and icon, which need the icon shipped in the release archive.
