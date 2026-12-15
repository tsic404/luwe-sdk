#!/usr/bin/env python3
"""Writes data/tzdb/<version>/zones.txt from compiled IANA tzdata.

The runtime accepts instants from year 0001 to 9999, so the generated table has
to answer every one of them. `zoneinfo` reads the TZif transition table and
also applies the POSIX TZ footer that zic writes for dates past the explicit
transitions, so scanning the whole instant range yields the rules the pinned
IANA release defines (history before 1970 and far-future seasons included).

Usage: tzdb-zones.py <zoneinfo-dir> <version> <output-dir>
"""

import datetime
import os
import sys
from zoneinfo import ZoneInfo

ZONES = (
    "UTC",
    "Asia/Shanghai",
    "America/New_York",
    "Europe/Berlin",
    "America/Asuncion",
    "Africa/Cairo",
)

UTC = datetime.timezone.utc
EPOCH = datetime.datetime(1970, 1, 1, tzinfo=UTC)
# Keep two days clear of the datetime bounds so converting a UTC instant to a
# local wall clock (UTC+14 / UTC-12) cannot overflow year 1 or year 9999.
FIRST = datetime.datetime(1, 1, 3, tzinfo=UTC)
LAST = datetime.datetime(9999, 12, 29, 23, 59, 59, tzinfo=UTC)
# Intervals between offset probes. Any DST season is longer than this, so no
# transition is skipped; candidates are then bisected to the second.
PROBE_STEP = datetime.timedelta(days=15)


def epoch_seconds(moment):
    return int((moment - EPOCH).total_seconds())


def offset_at(zone_info, epoch):
    moment = EPOCH + datetime.timedelta(seconds=epoch)
    return int(moment.astimezone(zone_info).utcoffset().total_seconds())


def transitions(zone, zoneinfo):
    path = os.path.join(zoneinfo, zone)
    with open(path, "rb") as handle:
        zone_info = ZoneInfo.from_file(handle, key=zone)
    start = epoch_seconds(FIRST)
    end = epoch_seconds(LAST)
    base = offset_at(zone_info, start)
    table = []
    previous = start
    previous_offset = base
    moment = start
    while moment < end:
        candidate = min(moment + int(PROBE_STEP.total_seconds()), end)
        offset = offset_at(zone_info, candidate)
        if offset != previous_offset:
            low = moment
            high = candidate
            while high - low > 1:
                middle = (low + high) // 2
                if offset_at(zone_info, middle) == previous_offset:
                    low = middle
                else:
                    high = middle
            table.append((high, offset))
            previous_offset = offset
        moment = candidate
    return base, table


def iso(moment):
    # Years before 1000 need explicit zero padding (`%Y` does not pad them).
    return (
        f"{moment.year:04d}-{moment.month:02d}-{moment.day:02d}"
        f"T{moment.hour:02d}:{moment.minute:02d}:{moment.second:02d}Z"
    )


def write_zone(out, zone, zoneinfo):
    base, table = transitions(zone, zoneinfo)
    out.write(f"zone {zone}\n")
    out.write(f"base {base}\n")
    for epoch, offset in table:
        out.write(f"transition {iso(EPOCH + datetime.timedelta(seconds=epoch))} {offset}\n")
    out.write("end\n")


def main():
    if len(sys.argv) != 4:
        raise SystemExit("usage: tzdb-zones.py <zoneinfo-dir> <version> <output-dir>")
    zoneinfo, version, output = sys.argv[1:4]
    os.makedirs(output, exist_ok=True)
    target = os.path.join(output, "zones.txt")
    with open(target, "w", encoding="utf-8") as out:
        out.write(f"# IANA tzdata {version} transitions for years 0001-9999\n")
        for zone in ZONES:
            write_zone(out, zone, zoneinfo)
    print(f"tzdb: wrote {target}", file=sys.stderr)


if __name__ == "__main__":
    main()
