{
  # Tools only (sops, age, python3): `nix develop ./secrets`. No secret is ever an input of this flake;
  # a path flake is copied into the world-readable /nix/store, so keep plaintext out of this directory.
  description = "sops + age tooling for the secrets helpers (optional; xbps-install sops age works too)";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
    in {
      devShells.${system}.default = pkgs.mkShell {
        packages = with pkgs; [ sops age python3 ];
        shellHook = ''export PATH="''${SECRETS_TOOLS:-$PWD}/bin:$PATH"'';
      };
    };
}
