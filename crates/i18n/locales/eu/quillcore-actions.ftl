# Quill: lo que dicen las tarjetas de permiso (una línea por cambio).
quillcore-actions-add-blocks = { $count ->
    [one] { $page }: gehitu bloke 1
   *[other] { $page }: gehitu { $count } bloke
}
quillcore-actions-edit-block = { $page }: aldatu bloke bat
quillcore-actions-remove-blocks = { $count ->
    [one] { $page }: kendu bloke 1
   *[other] { $page }: kendu { $count } bloke
}
quillcore-actions-create-page = Sortu orria: { $page }
quillcore-actions-root = erroa
quillcore-actions-set-icon = { $page }: jarri { $icon } ikonoa
quillcore-actions-remove-icon = { $page }: kendu ikonoa
quillcore-actions-create-task = { $page }: sortu zeregina: { $title }
quillcore-actions-update-task = { $page }: eguneratu zeregin bat
quillcore-actions-trash-with-subpages = { $count ->
    [one] Mugitu zakarrontzira: { $page } eta azpiorri 1
   *[other] Mugitu zakarrontzira: { $page } eta { $count } azpiorri
}
quillcore-actions-trash = Mugitu zakarrontzira: { $page }
quillcore-actions-delete-with-subpages = { $count ->
    [one] Betiko ezabatu: { $page } eta azpiorri 1
   *[other] Betiko ezabatu: { $page } eta { $count } azpiorri
}
quillcore-actions-empty-trash = { $count ->
    [one] Hustu zakarrontzia (orri 1)
   *[other] Hustu zakarrontzia ({ $count } orri)
}
quillcore-actions-setting-theme = Gaia
quillcore-actions-setting-accent = Azentua
quillcore-actions-setting-font = Izenburuen letra
quillcore-actions-appearance = Aldatu itxura: { $changes }

quillcore-actions-dest-start = Hasieran
quillcore-actions-dest-end = Amaieran
quillcore-actions-dest-after = Honen ondoren: { $block }
quillcore-actions-move-start = { $page } orriaren hasierara
quillcore-actions-move-end = { $page } orriaren amaierara
quillcore-actions-move-after = { $page } orrian, honen ondoren: { $block }
quillcore-actions-move-blocks = { $count ->
    [one] Mugitu bloke 1: { $place }
   *[other] Mugitu { $count } bloke: { $place }
}
quillcore-actions-convert-block = { $page }: bihurtu bloke bat ({ $kind })
quillcore-actions-restore-with-subpages = { $count ->
    [one] Atera zakarrontzitik: { $page } eta azpiorri 1
   *[other] Atera zakarrontzitik: { $page } eta { $count } azpiorri
}
quillcore-actions-restore = Atera zakarrontzitik: { $page }
quillcore-actions-trash-name = Zakarrontzia
quillcore-actions-change-fields = { $page }: aldatu { $what }
quillcore-actions-restore-version = { $page }: itzuli bertsio honetara: { $when }
quillcore-actions-untitled-event = (izenbururik gabe)
quillcore-actions-ev-days = { $from } – { $to } (egun osoa)
quillcore-actions-ev-all-day = { $day } (egun osoa)
quillcore-actions-ev-same-day = { $day }, { $from } – { $to }
quillcore-actions-ev-span = { $from_day } { $from } – { $to_day } { $to }
quillcore-actions-ev-at = { $day }, { $time }
quillcore-actions-ev-repeats = Errepikatzen da
quillcore-actions-ev-where = Non: { $value }
quillcore-actions-ev-calendar = Egutegia: { $value }
quillcore-actions-ev-absent = Ez dago
quillcore-actions-ev-deleted = Ezabatuta
quillcore-actions-create-event = { $calendar }: sortu gertaera: { $title }
quillcore-actions-edit-event = Aldatu gertaera: { $title }{ $scope }
quillcore-actions-delete-event = Ezabatu gertaera: { $title }{ $scope }
quillcore-actions-scope-one = {" "}(aldi hori soilik)
quillcore-actions-scope-following = {" "}(aldi hori eta hurrengoak)
quillcore-actions-field-width = Zabalera osoa
quillcore-actions-field-tags = Etiketak
quillcore-actions-field-description = Deskribapena
quillcore-actions-kind-paragraph = Paragrafoa
quillcore-actions-kind-h1 = 1. izenburua
quillcore-actions-kind-h2 = 2. izenburua
quillcore-actions-kind-h3 = 3. izenburua
quillcore-actions-kind-bullet = Zerrenda
quillcore-actions-kind-numbered = Zerrenda zenbakitua
quillcore-actions-kind-todo = Kontrol-laukia
quillcore-actions-kind-quote = Aipua
quillcore-actions-kind-callout = Oharra
quillcore-actions-kind-toggle = Zabalgarria
quillcore-actions-kind-code = Kodea
quillcore-actions-kind-block = Blokea
quillcore-actions-duplicate-page = Bikoiztu orria: { $page }
quillcore-actions-create-folder = Sortu karpeta: { $page }
