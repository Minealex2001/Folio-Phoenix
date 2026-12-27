# Repeticiones («Cada 2 semanas, lunes y miércoles, hasta el 31 de marzo»).
cal-repeat-days = { $n ->
    [one] Todos os dias
   *[other] A cada { $n } dias
}
cal-repeat-weeks = { $n ->
    [one] Toda semana
   *[other] A cada { $n } semanas
}
cal-repeat-months = { $n ->
    [one] Todo mês
   *[other] A cada { $n } meses
}
cal-repeat-years = { $n ->
    [one] Todo ano
   *[other] A cada { $n } anos
}
cal-repeat-weekday-range = De segunda a sexta
cal-repeat-on-weekday = { $head }, { $weekday }
cal-repeat-on-weekdays = { $head }, { $days }
cal-repeat-and = { $head } e { $last }
cal-repeat-month-day = { $head } no dia { $day }
cal-repeat-month-nth = { $head }, { $weekday } ({ $ordinal } vez no mês)
cal-repeat-on-date = { $head } em { $date }
cal-repeat-ord-1 = primeira
cal-repeat-ord-2 = segunda
cal-repeat-ord-3 = terceira
cal-repeat-ord-4 = quarta
cal-repeat-ord-5 = quinta
cal-repeat-ord-last = última
cal-repeat-until = { $text }, até { $date }
cal-repeat-count = { $count ->
    [one] { $text }, { $count } vez
   *[other] { $text }, { $count } vezes
}
cal-repeat-none = Não se repete
cal-repeat-weekdays-menu = Dias úteis (seg–sex)
