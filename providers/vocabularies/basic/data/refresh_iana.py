"""Writes iana-services.txt from IANA's service name and port number registry.

Usage: python refresh_iana.py service-names-port-numbers.csv iana-services.txt

The CSV is https://www.iana.org/assignments/service-names-port-numbers/service-names-port-numbers.csv.
Each output line is `name<TAB>ports<TAB>description`: one line per service name, its ports as
`<port or range>/<transport>` separated by spaces, ordered by the lowest port and then the name.
"""

import csv
import sys

TRANSPORTS = ("tcp", "udp", "sctp", "dccp")


def main(source: str, target: str) -> None:
    services: dict[str, dict] = {}
    with open(source, encoding="utf-8", newline="") as f:
        for row in csv.DictReader(f):
            name = row["Service Name"].strip().lower()
            port = row["Port Number"].strip()
            transport = row["Transport Protocol"].strip().lower()
            if not name or not port or transport not in TRANSPORTS:
                continue
            low = port.split("-", 1)[0]
            if not low.isdigit():
                continue
            entry = services.setdefault(name, {"ports": [], "description": "", "low": int(low)})
            spec = f"{port}/{transport}"
            if spec not in entry["ports"]:
                entry["ports"].append(spec)
            entry["low"] = min(entry["low"], int(low))
            if not entry["description"]:
                entry["description"] = " ".join(row["Description"].split()).replace("\t", " ")
    lines = [
        "# IANA Service Name and Transport Protocol Port Number Registry, one service a line:\n",
        "# name, ports, description, separated by tabs. Written by refresh_iana.py.\n",
    ]
    for name, e in sorted(services.items(), key=lambda kv: (kv[1]["low"], kv[0])):
        lines.append(f"{name}\t{' '.join(e['ports'])}\t{e['description']}\n")
    with open(target, "w", encoding="utf-8", newline="") as f:
        f.writelines(lines)


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
