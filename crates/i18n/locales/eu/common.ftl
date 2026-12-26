# Palabras que comparten muchas pantallas. Cada área tiene su propio fichero (<área>.ftl) con ids
# que empiezan por «<área>-».

common-ok = Ados
common-cancel = Utzi
common-save = Gorde
common-close = Itxi
common-delete = Ezabatu
common-remove = Kendu
common-edit = Editatu
common-rename = Aldatu izena
common-duplicate = Bikoiztu
common-copy = Kopiatu
common-paste = Itsatsi
common-cut = Ebaki
common-undo = Desegin
common-redo = Berregin
common-open = Ireki
common-add = Gehitu
common-create = Sortu
common-continue = Jarraitu
common-back = Atzera
common-next = Hurrengoa
common-done = Eginda
common-retry = Saiatu berriro
common-search = Bilatu
common-settings = Ezarpenak
common-yes = Bai
common-no = Ez
common-on = Aktibatuta
common-off = Desaktibatuta
common-none = Bat ere ez
common-loading = Kargatzen…
common-error = Errorea
common-untitled = Izenbururik gabe
common-today = Gaur
common-yesterday = Atzo
common-tomorrow = Bihar
common-more = Gehiago
common-learn-more = Informazio gehiago

# Meses (1-12), completos y abreviados.
common-month-1 = urtarrila
common-month-2 = otsaila
common-month-3 = martxoa
common-month-4 = apirila
common-month-5 = maiatza
common-month-6 = ekaina
common-month-7 = uztaila
common-month-8 = abuztua
common-month-9 = iraila
common-month-10 = urria
common-month-11 = azaroa
common-month-12 = abendua
common-month-short-1 = urt
common-month-short-2 = ots
common-month-short-3 = mar
common-month-short-4 = api
common-month-short-5 = mai
common-month-short-6 = eka
common-month-short-7 = uzt
common-month-short-8 = abu
common-month-short-9 = ira
common-month-short-10 = urr
common-month-short-11 = aza
common-month-short-12 = abe

# Días de la semana (1 = lunes … 7 = domingo), completos, abreviados y de una letra.
common-weekday-1 = astelehena
common-weekday-2 = asteartea
common-weekday-3 = asteazkena
common-weekday-4 = osteguna
common-weekday-5 = ostirala
common-weekday-6 = larunbata
common-weekday-7 = igandea
common-weekday-short-1 = al
common-weekday-short-2 = ar
common-weekday-short-3 = az
common-weekday-short-4 = og
common-weekday-short-5 = or
common-weekday-short-6 = lr
common-weekday-short-7 = ig
common-weekday-letter-1 = A
common-weekday-letter-2 = A
common-weekday-letter-3 = A
common-weekday-letter-4 = O
common-weekday-letter-5 = O
common-weekday-letter-6 = L
common-weekday-letter-7 = I

# Fechas. $day es el número del día; $month, el nombre del mes (common-month-N); $year, el año.
common-date-day-month = { $month } { $day }
common-date-day-month-year = { $year } { $month } { $day }
common-date-month-year = { $year } { $month }

# Tamaños y duraciones (el número ya viene formateado).
common-size-bytes = { $n } B
common-size-kb = { $n } KB
common-size-mb = { $n } MB
common-size-gb = { $n } GB
common-duration-seconds = { $n } s
common-duration-minutes = { $n } min
common-duration-hours = { $n } h
common-duration-days = { $n ->
    [one] { $n } egun
   *[other] { $n } egun
}
common-items = { $count ->
    [one] elementu { $count }
   *[other] { $count } elementu
}
common-pages = { $count ->
    [one] orri { $count }
   *[other] { $count } orri
}

common-file = Fitxategia
common-copy-link = Kopiatu esteka
common-copy-of = { $name } (kopia)
