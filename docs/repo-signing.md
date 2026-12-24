# Local package repo: indexing, signing, trust

- Repo location in the builder: `~/void-packages/hostdir/binpkgs` (restricted packages land in the same directory), mirrored to `out/binpkgs/` (gitignored) by `builder/fetch-binpkgs.sh`.
- `builder/sign-repo.sh`: generates `keys/void-iso-repo.pem` (RSA 4096, gitignored, never committed, `chmod 600`) on first use, copies it to the builder's tmpfs `/dev/shm` only for the duration of the call, re-indexes the repo (`xbps-rindex -f -a`), signs the repodata (`xbps-rindex --sign --signedby "void-iso local repo"`) and every package (`--sign-pkg`, `.sig2` files), deletes the key from the VM, syncs the repo to `out/binpkgs/` and exports the **public** key plist to `assets/xbps-keys/<fingerprint>.plist` (committed; fingerprint `90:93:fc:23:71:d4:70:ad:b2:05:fc:21:40:bb:46:47`).
- Back up `keys/void-iso-repo.pem` yourself; losing it means re-signing everything and re-distributing a new public key.

## Trust in mklive and the installed system
- A client trusts a repo key if `/var/db/xbps/keys/<fingerprint>.plist` exists in its root. Without it `xbps-install` prompts to import the key (non-interactive runs fail).
- mklive (Stage 5): include `assets/xbps-keys/*.plist` in the ISO's `/var/db/xbps/keys/` (mklive `-I <includedir>` with `var/db/xbps/keys/`) and, for building the image rootfs from the local repo, in the host keys dir used by `xbps-install -r` (mklive copies host keys into the rootfs; run it in the builder after copying the plist into the builder's `/var/db/xbps/keys/`). Use the repo as `-r /path/to/binpkgs` (a directory) or serve out/binpkgs with a local file URL.
- Installer (Stage 4/5): copy the same plist into the target's `/var/db/xbps/keys/` and add `/etc/xbps.d/10-void-iso.conf` with `repository=<where the packages live on the target>` (or install from the ISO's repo directory first, then drop the entry).
- `builder/test-install.sh` proves the flow: installs all packages into a scratch root inside the builder using only the committed public key plus the official mirror.
