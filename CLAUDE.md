# For Claude and other coding agents

Read `CONTRIBUTING.md` first: which parts to stay out of, and the rules. Then the issue you were given, then the code it names.

- Never build packages or an ISO on the user's own system, and never run `installer/main.sh` there: it erases disks. Use the builder machine
  (`docs/builder.md`) and QEMU (`docs/testing.md`).
- Never commit secrets or personal data. Check `git diff --cached` before each commit.
- Do not commit an ISO, a disk image, a package file or anything from `keys/`, `vm/` or `out/`.
- Say plainly what you did not test.
