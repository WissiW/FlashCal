# Sourced by package.sh and prove_arch.sh, so the tested exe is the shipped exe.
# Rust embeds the source path of every panic location. These remaps replace the build PC's
# folders (cargo home, registry index folder, this repo) with neutral names; scripts/check_binary.py
# checks the result. CARGO_ENCODED_RUSTFLAGS keeps folders with spaces in one argument.
# The last matching remap wins, so the registry folders come after the cargo home.
command -v cygpath >/dev/null || { echo "release_flags.sh: needs git-bash (cygpath)" >&2; return 1; }
_fc_home=$(cygpath -w "${CARGO_HOME:-$USERPROFILE\\.cargo}")
_fc_flags="--remap-path-prefix=$_fc_home=/cargo"
for _fc_d in "$(cygpath -u "$_fc_home")"/registry/src/*/; do
  [ -d "$_fc_d" ] && _fc_flags="$_fc_flags"$'\x1f'"--remap-path-prefix=$(cygpath -w "${_fc_d%/}")=/crates"
done
_fc_flags="$_fc_flags"$'\x1f'"--remap-path-prefix=$(cygpath -w "$PWD")=/src"
export CARGO_ENCODED_RUSTFLAGS="$_fc_flags"
unset _fc_home _fc_flags _fc_d
