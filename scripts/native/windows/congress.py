"""Recover votes from the first XP2 save after the session."""

import re
import sqlite3
import struct

from audit import gameplay_database
from saves import read_save


def ballots(data, turn, names, special=False):
    # WorldCongress v11 stores the last normal and special turns, followed
    # by the number of established turns and the active resolution vector.
    stamp = re.escape(struct.pack("<i", turn))
    sessions = b"...." + stamp if special else stamp + b"...."
    pattern = re.compile(
        re.escape(struct.pack("<i", 11)) + b"...." + sessions
        + b"...." + rb"[\x01-\x03]\0\0\0\x07\0\0\0", re.S
    )
    # The first resolution key follows the 24-byte header, version
    # and 64 four-byte vote counts.
    starts = []
    for match in pattern.finditer(data):
        issue, = struct.unpack_from("<i", data, match.start() + 28 + 64 * 4)
        if names.get(issue, "").startswith("WC_RES_"):
            starts.append(match.start())
    if len(starts) != 1:
        raise ValueError(f"turn {turn}: expected one WorldCongress archive, found {len(starts)}")
    pos = starts[0] + 20

    def read(n=1):
        nonlocal pos
        values = struct.unpack_from(f"<{n}i", data, pos)
        pos += n * 4
        return values

    votes = []
    for _ in range(read()[0]):
        if read()[0] != 7:
            raise ValueError(f"turn {turn}: unknown resolution version")
        counts = read(64)
        issue, _, _ = read(3)
        options = read(64)
        # Skip the winning result. The target stream holds each player's
        # candidate list, then their own choice, including losing votes.
        read(3)
        for _ in range(64):
            size, = read()
            if not 0 <= size <= 256:
                raise ValueError(f"turn {turn}: invalid Congress target count {size}")
            read(size)
        for owner, (count, option, target) in enumerate(zip(counts, options, read(64))):
            if count == 0:
                continue
            if count < 0 or option not in (1, 2):
                raise ValueError(f"turn {turn}: invalid ballot for player {owner}")
            votes.append(dict(owner=owner, issue=names[issue], support=option == 1,
                              target=names.get(target, target), votes=count))
    if special:
        votes.clear()  # The regular resolutions remain in the archive.
    for _ in range(read()[0]):
        if read()[0] != 6:
            raise ValueError(f"turn {turn}: unknown discussion version")
        target, = read()
        counts = read(64)
        _, issue, size = read(3)
        if not 0 <= size <= 256:
            raise ValueError(f"turn {turn}: invalid discussion count {size}")
        read(size)
        _, activated = read(2)
        if activated == turn:
            for owner, count in enumerate(counts):
                if count:
                    votes.append(dict(owner=owner, issue=names[issue], support=count > 0,
                                      target=target, votes=abs(count)))
    return sorted(votes, key=lambda v: v["owner"])


def sessions(rows, run):
    names = None
    session = None
    for row in rows:
        purpose = row.get("purpose")
        if row["kind"] == "special_session":
            session = row
            continue
        if purpose == "World Congress Resolutions":
            session = row
        elif session and purpose in (
            "Random congress resolution target", "Random World Congress Discussion Side",
            "Random World Congress Discussion Votes",
        ):
            session = dict(session, event_index=row["event_index"])
        elif session:
            if names is None:
                db = gameplay_database(run)
                with sqlite3.connect(f"{db.as_uri()}?mode=ro", uri=True) as conn:
                    names = dict(conn.execute("SELECT Hash, Type FROM Types"))
            turn = session["turn"]
            data = read_save(run / f"state-{turn:06}.bin")
            yield dict(kind="congress", name="ballots", turn=turn, phase="world",
                       step=session["step"], event_index=session["event_index"],
                       ballots=ballots(data, turn, names, session["kind"] == "special_session"))
            session = None
        yield row
