# The signed package repository

The ISO carries Boid's own packages as a signed xbps repository.

- The packages are built in `~/void-packages/hostdir/binpkgs` in the builder and mirrored to `out/binpkgs/` (ignored by git) by
  `builder/fetch-binpkgs.sh`.
- `builder/sign-repo.sh` creates `keys/void-iso-repo.pem` (RSA 4096, ignored by git, mode 600) on first use. For the duration of the call
  it copies the key into the builder's memory (`/dev/shm`), rebuilds the index, signs the index and every package, and removes the key from
  the builder again. It then exports the **public** key to `assets/xbps-keys/<fingerprint>.plist`.
- Back up `keys/void-iso-repo.pem` and never publish it. If you lose it, you have to sign everything again with a new key.

## Who trusts the key
- xbps trusts a repository key if `/var/db/xbps/keys/<fingerprint>.plist` exists. Without it, `xbps-install` asks before it imports the key,
  and a non-interactive run fails.
- The ISO build (`iso/build-live.sh`) puts the public key into void-mklive's key folder, so it ends up in the image; the installer copies
  it to the new system.
- `builder/test-install.sh` checks this: it installs the packages into an empty root in the builder, trusting only the exported public key
  and the official mirror.
