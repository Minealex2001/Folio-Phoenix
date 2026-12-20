# Recurrences ("Every 2 weeks on Monday and Wednesday, until March 31").
cal-repeat-days = { $n ->
    [one] Every day
   *[other] Every { $n } days
}
cal-repeat-weeks = { $n ->
    [one] Every week
   *[other] Every { $n } weeks
}
cal-repeat-months = { $n ->
    [one] Every month
   *[other] Every { $n } months
}
cal-repeat-years = { $n ->
    [one] Every year
   *[other] Every { $n } years
}
cal-repeat-weekday-range = Monday to Friday
cal-repeat-on-weekday = { $head } on { $weekday }
cal-repeat-on-weekdays = { $head } on { $days }
cal-repeat-and = { $head } and { $last }
cal-repeat-month-day = { $head } on day { $day }
cal-repeat-month-nth = { $head } on the { $ordinal } { $weekday }
cal-repeat-on-date = { $head } on { $date }
cal-repeat-ord-1 = first
cal-repeat-ord-2 = second
cal-repeat-ord-3 = third
cal-repeat-ord-4 = fourth
cal-repeat-ord-5 = fifth
cal-repeat-ord-last = last
cal-repeat-until = { $text }, until { $date }
cal-repeat-count = { $count ->
    [one] { $text }, once
   *[other] { $text }, { $count } times
}
cal-repeat-none = Does not repeat
cal-repeat-weekdays-menu = Weekdays (Mon–Fri)
