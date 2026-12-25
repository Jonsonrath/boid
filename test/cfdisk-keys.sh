# shellcheck shell=bash
# sourced by test/wizard.sh in manual mode (cfdisk is open on the blank disk, label-type menu showing): GPT label, ESP 4G (type EFI System),
# root 16G (Linux filesystem), home = rest; write ("yes"), quit. cfdisk edits the size field in place (prefilled), hence the backspaces.
cf_size() { for _ in 1 2 3 4 5; do $Q send-key backspace >/dev/null; done; t "$1"; k ret; }
k ret; sleep 2                                    # label type: gpt
k ret; cf_size 4G; shot cfdisk-esp-created        # New (default button) -> size 4G
k right; k ret; k home; k ret                     # Type -> first entry "EFI System"
if [ "${CFG:-}" = S-01 ]; then k down; k ret; k ret       # free space -> New, rest (S-01: the LUKS container, one partition)
else
  k down; k ret; cf_size 16G                      # free space -> New 16G (root)
  k down; k ret; k ret                            # free space -> New, rest (home)
fi
shot cfdisk-table
k right; k right; k right; k ret; sleep 1; t yes; PAUSE=1 k ret; sleep 4; shot cfdisk-written   # Write -> yes
k q; sleep 3
