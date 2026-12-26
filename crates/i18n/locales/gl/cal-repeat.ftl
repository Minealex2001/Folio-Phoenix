# Repeticiones («Cada 2 semanas, lunes y miércoles, hasta el 31 de marzo»).
cal-repeat-days = { $n ->
    [one] Cada día
   *[other] Cada { $n } días
}
cal-repeat-weeks = { $n ->
    [one] Cada semana
   *[other] Cada { $n } semanas
}
cal-repeat-months = { $n ->
    [one] Cada mes
   *[other] Cada { $n } meses
}
cal-repeat-years = { $n ->
    [one] Cada ano
   *[other] Cada { $n } anos
}
cal-repeat-weekday-range = De luns a venres
cal-repeat-on-weekday = { $head } o { $weekday }
cal-repeat-on-weekdays = { $head }, { $days }
cal-repeat-and = { $head } e { $last }
cal-repeat-month-day = { $head } o día { $day }
cal-repeat-month-nth = { $head } o { $ordinal } { $weekday }
cal-repeat-on-date = { $head } o { $date }
cal-repeat-ord-1 = primeiro
cal-repeat-ord-2 = segundo
cal-repeat-ord-3 = terceiro
cal-repeat-ord-4 = cuarto
cal-repeat-ord-5 = quinto
cal-repeat-ord-last = último
cal-repeat-until = { $text }, ata o { $date }
cal-repeat-count = { $count ->
    [one] { $text }, { $count } vez
   *[other] { $text }, { $count } veces
}
cal-repeat-none = Non se repite
cal-repeat-weekdays-menu = Días laborables (lun–ven)
