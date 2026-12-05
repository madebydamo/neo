import os
import sqlite3
import sys

db = "/nix/var/nix/db/db.sqlite"
if not os.path.ismount("/nix/store"):
    sys.exit("nix-db: /nix/store is not mounted; refusing")
con = sqlite3.connect(db)
con.execute("pragma foreign_keys = off")
missing = [
    row[0]
    for row in con.execute("select id, path from ValidPaths")
    if not os.path.lexists(row[1])
]
if not missing:
    print("nix-db: no missing store paths")
    sys.exit(0)
# A reboot drops guest builds that lived on the tmpfs store. If the
# store itself is missing, nearly every row looks gone; do not wipe it.
if len(missing) > 2000:
    sys.exit(f"nix-db: {len(missing)} missing paths is more than a reboot should drop; refusing")
print(f"nix-db: dropping {len(missing)} missing store paths")

def chunks(items, size=400):
    for i in range(0, len(items), size):
        yield items[i : i + size]

for chunk in chunks(missing):
    marks = ",".join("?" * len(chunk))
    con.execute(
        f"delete from Refs where referrer in ({marks}) or reference in ({marks})",
        chunk + chunk,
    )
    con.execute(f"delete from DerivationOutputs where drv in ({marks})", chunk)
    con.execute(f"delete from ValidPaths where id in ({marks})", chunk)
con.commit()
