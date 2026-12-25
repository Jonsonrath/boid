{
  description = "Java dev shell";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
    in {
      devShells.${system}.default = pkgs.mkShell {
        packages = with pkgs; [ jdk25 gradle_9 maven jdt-language-server ];
        JAVA_HOME = "${pkgs.jdk25}";
      };
    };
}
