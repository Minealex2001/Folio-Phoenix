# Repeticiones («Cada 2 semanas, lunes y miércoles, hasta el 31 de marzo»).
cal-repeat-days = { $n ->
    [one] Egunero
   *[other] { $n } egunean behin
}
cal-repeat-weeks = { $n ->
    [one] Astero
   *[other] { $n } astean behin
}
cal-repeat-months = { $n ->
    [one] Hilero
   *[other] { $n } hilabetean behin
}
cal-repeat-years = { $n ->
    [one] Urtero
   *[other] { $n } urtean behin
}
cal-repeat-weekday-range = Astelehenetik ostiralera
cal-repeat-on-weekday = { $head }, { $weekday }
cal-repeat-on-weekdays = { $head }, { $days }
cal-repeat-and = { $head } eta { $last }
cal-repeat-month-day = { $head }, { $day }. egunean
cal-repeat-month-nth = { $head }, { $ordinal } { $weekday }
cal-repeat-on-date = { $head }, { $date }
cal-repeat-ord-1 = lehen
cal-repeat-ord-2 = bigarren
cal-repeat-ord-3 = hirugarren
cal-repeat-ord-4 = laugarren
cal-repeat-ord-5 = bosgarren
cal-repeat-ord-last = azken
cal-repeat-until = { $text }, amaiera-data: { $date }
cal-repeat-count = { $count ->
    [one] { $text }, { $count } aldiz
   *[other] { $text }, { $count } aldiz
}
cal-repeat-none = Ez da errepikatzen
cal-repeat-weekdays-menu = Lanegunak (al–or)
