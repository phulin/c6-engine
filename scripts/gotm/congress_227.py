"""Settlement and activation records from the GOTM 227 submission."""


def attach_congress(core, save, pair):
    check = save.require
    seats = pair["favor_accounts"] = []
    congress = [3475972, 6373760, 8556594, 11248952, 13166825, 15062369, 17202960, 19670886]
    units = [3903885, 6665671, 8897696, 11468811, 13430675, 15355432, 17543405, 20020676]
    for seat, (ledger, unit_table) in enumerate(zip(congress, units)):
        r = save.Reader(core, 35514721 + 7160 * seat)
        check(r.read("5siii") == (b"Favor", seat + 1, 0, 221), "bad Favor series")
        samples = [r.read("ii") for _ in range(221)]
        check([t for t, _ in samples] == list(range(1, 222)), "missing Favor sample")
        balances = [0] + [v for _, v in samples]
        r = save.Reader(core, ledger - 4)
        version, current, gross, entering = r.read("4i")
        check(version == 12 and current == balances[-1] and entering == balances[210],
              "bad Congress balances")
        r = save.Reader(core, unit_table - 20)
        previous, active, gains, _, _, n, first = r.read("6iI")
        check(n == 144 and first == save.type_id("UNIT_SETTLER"), "bad Stats unit table")
        # Later seats still have the prior activation. Use the latest
        # matching pair when a flat balance makes both dates possible.
        matches = [t for t in (220, 221) if [previous, active] == balances[t-1:t+1]]
        check(bool(matches), "bad activation balances")
        turn = max(matches)
        r = save.Reader(core, unit_table + 4 + 8 * n)
        projects = dict(r.read("Ii") for _ in range(r.count()))
        check(len(projects) == 38, "bad project counters")
        seats.append(dict(gross=gross, gains=gains, entering=entering, balances=balances,
                          turn=turn, aid_projects=projects[save.type_id("PROJECT_SEND_AID")]))

    # World Congress v11, resolutions v7. Each target has 64 option lists
    # and a separate array of the final selections.
    r = save.Reader(core, 33794131)
    check(r.read("6i") == (11, 11, 210, 186, 221, 3), "unexpected sessions")
    resolutions = pair["resolutions"] = []
    classes = [save.type_id("PROMOTION_CLASS_" + k) for k in (
        "RECON", "MELEE", "RANGED", "SIEGE", "ANTI_CAVALRY", "LIGHT_CAVALRY", "HEAVY_CAVALRY")]
    for index, key in enumerate(("MILITARY_ADVISORY", "TRADE_TREATY", "DIPLOVICTORY")):
        check(r.read("i") == (7,), "bad resolution")
        votes = r.read("64i")
        check(r.read("I") == (save.type_id("WC_RES_" + key),), "unexpected resolution")
        _, winner = r.read("Ii")
        options = r.read("64i")
        check(r.read("i") == (1,), "missing resolution target")
        check(r.read("i") == (2 if index else 3,), "bad resolution target")
        final, = r.read("I")
        allowed = [r.read("I" * r.count()) for _ in range(64)]
        choices = r.read("64I")
        check(all(choices[j] in allowed[j] for j in range(8)) and not any(votes[8:]),
              "bad resolution choices")
        if not index:
            check(list(allowed[0]) == classes, "unexpected promotion classes")
            choices = [classes.index(k) for k in choices[:8]]
            final = classes.index(final)
        resolutions.append(dict(target=final, option=options[winner],
                                ballots=list(zip(choices[:8], options[:8], votes[:8]))))
    check(r.count() == 3, "bad discussions")
    discussions = pair["discussions"] = []
    for target in (7, 0, -1):
        check(r.read("ii") == (6, target), "bad discussion")
        votes = r.read("64i")
        kind = save.type_id("WC_EMERGENCY_" + ("WORLD_FAIR" if target < 0 else "REQUEST_AID"))
        turn = 210 if target < 0 else 186
        check(r.read("iIiIii") == (target, kind, 1, kind, 1, turn), "bad passed discussion")
        discussions.append(votes[:8])

    # Emergency::Instance v10. Completed entries store the last scoring turn.
    scores = pair["aid_scores"] = []
    r = save.Reader(core, 33308543)
    for target in (7, 0):
        check(r.read("iiIiiBB") == (10, target, save.type_id("EMERGENCY_SEND_AID"),
                                    186, 216, 1, 0), "bad aid interval")
        members = r.read("i" * r.count())
        check(r.read("iiiBi") == (1, target, 1, 1, 1), "bad aid data")
        r.read("B" * r.count())
        check(r.string() == "" and r.read("B") == (0,), "bad aid tail")
        check(r.count() == 64, "bad aid scores")
        points = r.read("64i")
        scores.append([[j, points[j]] for j in members])
