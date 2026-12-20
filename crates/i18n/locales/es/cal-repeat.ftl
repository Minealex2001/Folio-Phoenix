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
    [one] Cada año
   *[other] Cada { $n } años
}
cal-repeat-weekday-range = De lunes a viernes
cal-repeat-on-weekday = { $head } el { $weekday }
cal-repeat-on-weekdays = { $head }, { $days }
cal-repeat-and = { $head } y { $last }
cal-repeat-month-day = { $head } el día { $day }
cal-repeat-month-nth = { $head } el { $ordinal } { $weekday }
cal-repeat-on-date = { $head } el { $date }
cal-repeat-ord-1 = primer
cal-repeat-ord-2 = segundo
cal-repeat-ord-3 = tercer
cal-repeat-ord-4 = cuarto
cal-repeat-ord-5 = quinto
cal-repeat-ord-last = último
cal-repeat-until = { $text }, hasta el { $date }
cal-repeat-count = { $count ->
    [one] { $text }, { $count } vez
   *[other] { $text }, { $count } veces
}
cal-repeat-none = No se repite
cal-repeat-weekdays-menu = Días laborables (lun–vie)
