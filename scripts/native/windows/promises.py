"""Read the parties, topic and answer of a diplomatic warning from XP2."""

import re
import struct

from saves import read_save


# Player::Diplomacy v50 writes promises, incursions and last promises just
# before the blocked-unit flags, alliance points and banned diplomatic actions.
# Match both index tables by count and first key in the installed catalog.
END = re.compile(
    re.escape(struct.pack("<ii", 144, -798712536)) + b".{716}"
    + re.escape(struct.pack("<i", 64)) + b".{256}"
    + re.escape(struct.pack("<ii", 42, -667497220)), re.S
)
START = re.compile(rb"(?=[\x01-\x40]\0\0\0.\0\0\0\x01\0\0\0.\0\0\0)", re.S)
# Troop pledges are a different interaction without a paid request.
TOPICS = {
    -86028203: "settlement",
    -279009087: "conversion",
    -1030182756: "espionage",
    323465375: "excavation",
}


def decisions(data, pos, end, turn):
    def read(n):
        nonlocal pos
        fields = struct.unpack_from(f"<{n}i", data, pos)
        pos += n * 4
        return fields

    choices = []
    for table in ("current", "incursions", "last"):
        size, = read(1)
        if not 0 <= size <= 64:
            return
        for _ in range(size):
            target, version, count = read(3)
            if version != 1 or not 0 <= target < 64 or not 0 <= count <= 24:
                return
            for _ in range(count):
                topic, value = read(2)
                if table == "incursions":
                    if not 0 <= value <= (end - pos) // 4:
                        return
                    pos += value * 4
                else:
                    if value != 50:
                        return
                    made, flags, _ = read(3)
                    if table == "current" and made == turn and topic in TOPICS:
                        choices.append((target, TOPICS[topic], not (flags & 1)))
    if pos == end and choices:
        return choices


def warnings(run, owner, turn):
    data = read_save(run / f"state-{turn:06d}.bin")
    ends = [m.start() for m in END.finditer(data)]
    if len(ends) != 17 or owner >= 6:
        raise ValueError(f"unexpected player diplomacy archives at turn {turn}")
    end = ends[owner]
    start = ends[owner - 1] if owner else 0
    matches = [rows for m in START.finditer(data, start, end)
               if (rows := decisions(data, m.start(), end, turn))]
    if len(matches) != 1:
        raise ValueError(f"ambiguous promise archive at turn {turn} for {owner}")
    return matches[0]


def warning(remaining, request, response, refused_by=None):
    owner = request["owner"]
    # REQUEST and REFUND identify the two statement calls and their order.
    # The decisions come from PromiseData. Never import the favor amounts.
    choices = [(target, topic, accepted) for target, topic, accepted in remaining
               if (target if accepted else owner) == response["owner"]
               and (refused_by is None or target == refused_by)
               and accepted == (response["reason"] == 10)]
    # Refusals refund the requester. Two topics with identical parties
    # and answers are indistinguishable in the event stream (68, 1862258).
    # Consume each once in PromiseData order. Never guess the other party.
    if len({c[0] for c in choices}) != 1:
        raise ValueError(f"ambiguous warning at {request['event_index']}")
    target, topic, accepted = choices[0]
    remaining.remove(choices[0])
    yield dict(request, kind="action", name="request_promise", target=target, topic=topic)
    yield dict(response, kind="action", name="answer_promise", owner=target,
               requester=owner, topic=topic, accept=accepted)
