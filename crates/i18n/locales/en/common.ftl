# Words many screens share. Each area has its own file (<area>.ftl) whose ids start with «<area>-».

common-ok = OK
common-cancel = Cancel
common-save = Save
common-close = Close
common-delete = Delete
common-remove = Remove
common-edit = Edit
common-rename = Rename
common-duplicate = Duplicate
common-copy = Copy
common-paste = Paste
common-cut = Cut
common-undo = Undo
common-redo = Redo
common-open = Open
common-add = Add
common-create = Create
common-continue = Continue
common-back = Back
common-next = Next
common-done = Done
common-retry = Try again
common-search = Search
common-settings = Settings
common-yes = Yes
common-no = No
common-on = On
common-off = Off
common-none = None
common-loading = Loading…
common-error = Error
common-untitled = Untitled
common-today = Today
common-yesterday = Yesterday
common-tomorrow = Tomorrow
common-more = More
common-learn-more = Learn more

# Months (1-12), full and short.
common-month-1 = January
common-month-2 = February
common-month-3 = March
common-month-4 = April
common-month-5 = May
common-month-6 = June
common-month-7 = July
common-month-8 = August
common-month-9 = September
common-month-10 = October
common-month-11 = November
common-month-12 = December
common-month-short-1 = Jan
common-month-short-2 = Feb
common-month-short-3 = Mar
common-month-short-4 = Apr
common-month-short-5 = May
common-month-short-6 = Jun
common-month-short-7 = Jul
common-month-short-8 = Aug
common-month-short-9 = Sep
common-month-short-10 = Oct
common-month-short-11 = Nov
common-month-short-12 = Dec

# Weekdays (1 = Monday … 7 = Sunday), full, short and one letter.
common-weekday-1 = Monday
common-weekday-2 = Tuesday
common-weekday-3 = Wednesday
common-weekday-4 = Thursday
common-weekday-5 = Friday
common-weekday-6 = Saturday
common-weekday-7 = Sunday
common-weekday-short-1 = Mon
common-weekday-short-2 = Tue
common-weekday-short-3 = Wed
common-weekday-short-4 = Thu
common-weekday-short-5 = Fri
common-weekday-short-6 = Sat
common-weekday-short-7 = Sun
common-weekday-letter-1 = M
common-weekday-letter-2 = T
common-weekday-letter-3 = W
common-weekday-letter-4 = T
common-weekday-letter-5 = F
common-weekday-letter-6 = S
common-weekday-letter-7 = S

# Dates. $day is the day number; $month, the month's name (common-month-N); $year, the year.
common-date-day-month = { $month } { $day }
common-date-day-month-year = { $month } { $day }, { $year }
common-date-month-year = { $month } { $year }

# Sizes and durations (the number comes already formatted).
common-size-bytes = { $n } B
common-size-kb = { $n } KB
common-size-mb = { $n } MB
common-size-gb = { $n } GB
common-duration-seconds = { $n } s
common-duration-minutes = { $n } min
common-duration-hours = { $n } h
common-duration-days = { $n ->
    [one] { $n } day
   *[other] { $n } days
}
common-items = { $count ->
    [one] { $count } item
   *[other] { $count } items
}
common-pages = { $count ->
    [one] { $count } page
   *[other] { $count } pages
}

common-file = File
common-copy-link = Copy link
common-copy-of = { $name } (copy)
