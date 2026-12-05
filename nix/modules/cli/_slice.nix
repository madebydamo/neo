# `slice name root keepDir keepFile`: a copy of `root` hashed only from the files
# kept. `keepFile rel base` decides files, `keepDir rel` child directories (the
# root itself is always kept); a rejected directory skips everything under it.
{lib}: name: root: keepDir: keepFile:
lib.cleanSourceWith {
  inherit name;
  src = root;
  filter = path: type: let
    rootStr = toString root;
    rel = lib.removePrefix "${rootStr}/" (toString path);
    base = baseNameOf path;
  in
    if toString path == rootStr
    then true
    else if type == "directory"
    then keepDir rel
    else keepFile rel base;
}
