# Example Nix dev shells
One flake per language (C/C++, Rust, Go, Python, Java, Node). Copy a directory into your project, or use it in place:

    cd ~/dev-shells/rust && direnv allow     # nix-direnv loads the shell on `cd`, cached, no re-eval
    nix develop ~/dev-shells/go              # or enter it by hand
    nix flake check ~/dev-shells/python

Needs the `nix-daemon` runit service (enabled in the Full profile), your user in no special group (the daemon builds as `nixbld`),
and network for nixpkgs / cache.nixos.org. `/etc/nix/nix.conf`: sandbox = true, experimental-features = nix-command flakes.
Pin nixpkgs per project with `nix flake lock` (flake.lock is not shipped: it is generated on first use and should be committed in your project).
