# Repeticiones («Cada 2 semanas, lunes y miércoles, hasta el 31 de marzo»).
cal-repeat-days = { $n ->
    [one] Cada dia
   *[other] Cada { $n } dies
}
cal-repeat-weeks = { $n ->
    [one] Cada setmana
   *[other] Cada { $n } setmanes
}
cal-repeat-months = { $n ->
    [one] Cada mes
   *[other] Cada { $n } mesos
}
cal-repeat-years = { $n ->
    [one] Cada any
   *[other] Cada { $n } anys
}
cal-repeat-weekday-range = De dilluns a divendres
cal-repeat-on-weekday = { $head } el { $weekday }
cal-repeat-on-weekdays = { $head }, { $days }
cal-repeat-and = { $head } i { $last }
cal-repeat-month-day = { $head } el dia { $day }
cal-repeat-month-nth = { $head }, { $ordinal } { $weekday }
cal-repeat-on-date = { $head } el dia { $date }
cal-repeat-ord-1 = el primer
cal-repeat-ord-2 = el segon
cal-repeat-ord-3 = el tercer
cal-repeat-ord-4 = el quart
cal-repeat-ord-5 = el cinquè
cal-repeat-ord-last = l'últim
cal-repeat-until = { $text }, fins al dia { $date }
cal-repeat-count = { $count ->
    [one] { $text }, { $count } vegada
   *[other] { $text }, { $count } vegades
}
cal-repeat-none = No es repeteix
cal-repeat-weekdays-menu = Dies laborables (dl–dv)
