# Palabras que comparten muchas pantallas. Cada área tiene su propio fichero (<área>.ftl) con ids
# que empiezan por «<área>-».

common-ok = Aceptar
common-cancel = Cancelar
common-save = Guardar
common-close = Cerrar
common-delete = Borrar
common-remove = Quitar
common-edit = Editar
common-rename = Cambiar nombre
common-duplicate = Duplicar
common-copy = Copiar
common-paste = Pegar
common-cut = Cortar
common-undo = Deshacer
common-redo = Rehacer
common-open = Abrir
common-add = Añadir
common-create = Crear
common-continue = Continuar
common-back = Atrás
common-next = Siguiente
common-done = Hecho
common-retry = Reintentar
common-search = Buscar
common-settings = Ajustes
common-yes = Sí
common-no = No
common-on = Activado
common-off = Desactivado
common-none = Ninguno
common-loading = Cargando…
common-error = Error
common-untitled = Sin título
common-today = Hoy
common-yesterday = Ayer
common-tomorrow = Mañana
common-more = Más
common-learn-more = Más información

# Meses (1-12), completos y abreviados.
common-month-1 = enero
common-month-2 = febrero
common-month-3 = marzo
common-month-4 = abril
common-month-5 = mayo
common-month-6 = junio
common-month-7 = julio
common-month-8 = agosto
common-month-9 = septiembre
common-month-10 = octubre
common-month-11 = noviembre
common-month-12 = diciembre
common-month-short-1 = ene
common-month-short-2 = feb
common-month-short-3 = mar
common-month-short-4 = abr
common-month-short-5 = may
common-month-short-6 = jun
common-month-short-7 = jul
common-month-short-8 = ago
common-month-short-9 = sept
common-month-short-10 = oct
common-month-short-11 = nov
common-month-short-12 = dic

# Días de la semana (1 = lunes … 7 = domingo), completos, abreviados y de una letra.
common-weekday-1 = lunes
common-weekday-2 = martes
common-weekday-3 = miércoles
common-weekday-4 = jueves
common-weekday-5 = viernes
common-weekday-6 = sábado
common-weekday-7 = domingo
common-weekday-short-1 = lun
common-weekday-short-2 = mar
common-weekday-short-3 = mié
common-weekday-short-4 = jue
common-weekday-short-5 = vie
common-weekday-short-6 = sáb
common-weekday-short-7 = dom
common-weekday-letter-1 = L
common-weekday-letter-2 = M
common-weekday-letter-3 = X
common-weekday-letter-4 = J
common-weekday-letter-5 = V
common-weekday-letter-6 = S
common-weekday-letter-7 = D

# Fechas. $day es el número del día; $month, el nombre del mes (common-month-N); $year, el año.
common-date-day-month = { $day } de { $month }
common-date-day-month-year = { $day } de { $month } de { $year }
common-date-month-year = { $month } de { $year }

# Tamaños y duraciones (el número ya viene formateado).
common-size-bytes = { $n } B
common-size-kb = { $n } KB
common-size-mb = { $n } MB
common-size-gb = { $n } GB
common-duration-seconds = { $n } s
common-duration-minutes = { $n } min
common-duration-hours = { $n } h
common-duration-days = { $n ->
    [one] { $n } día
   *[other] { $n } días
}
common-items = { $count ->
    [one] { $count } elemento
   *[other] { $count } elementos
}
common-pages = { $count ->
    [one] { $count } página
   *[other] { $count } páginas
}

common-file = Archivo
common-copy-link = Copiar enlace
common-copy-of = { $name } (copia)
