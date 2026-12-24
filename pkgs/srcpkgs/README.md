# Custom xbps-src templates (overlay)

One directory per package: `pkgs/srcpkgs/<name>/template` (plus any `files/`, `patches/`, `INSTALL`, `*.runit` service dirs
exactly as in upstream void-packages `srcpkgs/<name>/`). These are the only package definitions we version.

Workflow (the Fedora host never builds anything):

1. `builder/up.sh` - start the isolated builder VM.
2. `builder/sync-overlay.sh` - rsync this directory into `~/void-packages/srcpkgs/` inside the VM (copy, not symlink: xbps-src
   resolves templates inside its masterdir chroot). A template named like an upstream one overrides it for our builds.
3. `builder/build-pkg.sh <name>` - sync + `./xbps-src pkg <name>` in the VM + pull the result to `out/binpkgs/` (gitignored).
4. ISO builds add `out/binpkgs` / the builder's `hostdir/binpkgs` as an extra repo (`mkiso.sh -r`).

Conventions: pin `version=` and `checksum=` of every source (record URL + sha256); mark `restricted=yes` + `nostrip` etc. for
proprietary repacks (personal ISO only, never redistributed - D-OQ7); custom runit services go in `files/<svc>/run` and are installed
to `/etc/sv/<svc>`; never enable a service by default unless the spec says so. `xlint <name>` (xtools) must pass.
