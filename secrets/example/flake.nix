{
  # Example project dev shell that consumes a sops secret at run time. The flake only names the ENCRYPTED file's
  # path in the environment; the secret is decrypted by `sops exec-env` into the child's environment (no file, not in /nix/store).
  description = "dev shell consuming a sops secret (dummy example)";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
    in {
      devShells.${system}.default = pkgs.mkShell {
        packages = with pkgs; [ sops age ];
        shellHook = ''
          export SECRETS_FILE="''${SECRETS_FILE:-$PWD/dev.enc.json}"
          with-secrets() { sops exec-env "$SECRETS_FILE" "$*"; }   # with-secrets 'cmd args' : keys of the JSON become env vars of cmd only
        '';
      };
    };
}
