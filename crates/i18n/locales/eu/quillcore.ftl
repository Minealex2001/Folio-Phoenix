# Quill (parte de la libreta): fechas, recuerdos y textos sueltos.

# Se añade tras un día: «lunes, 14 de diciembre de 2026 a las 10:30».
quillcore-day-at = { $day }, { $time }

quillcore-memory-from-chat = txata
quillcore-memory-from-note = oharra
quillcore-memory-from-meeting = bilera
quillcore-memory-manual = eskuz gehitua
quillcore-memory-from = iturria
quillcore-memory-origin = { $what } «{ $label }»
quillcore-memory-title = Oroitzapena · { $origin }

# Memoria automática (las instrucciones al modelo están en inglés en crates/quill/src/memory.rs).

quillcore-memory-store-error = Ezin izan da memoria irakurri edo gorde

# Quill y la web
quillcore-web-searching = Webean «{ $query }» bilatzen
quillcore-web-reading = { $site } irakurtzen
quillcore-web-reading-page = Web-orri bat irakurtzen

# El bucle de herramientas
quillcore-agent-no-tools = Eredu honek ezin du aldaketarik egin; erantzun bakarrik egiten du.
quillcore-agent-max-steps = Quill gelditu egin da { $count } tresna-errondaren ondoren amaitu gabe. Behar izanez gero, eskatu berriro xehetasun gehiagorekin.
quillcore-agent-provider-search = hornitzailearen bilaketa
quillcore-embeddings-unexpected = Embedding-ereduak ustekabeko erantzun bat itzuli du

# -- Quill Cloud --
quillcore-cloud-in-eu = { $name } (EB)
quillcore-cloud-at-home = { $name } (zure zerbitzarian)
quillcore-cloud-no-ink = Ez da tintarik geratzen
quillcore-cloud-no-today = Gaurko ez zaizu erantzunik geratzen
quillcore-cloud-no-many = Itxaron beste erantzunak amaitu arte
quillcore-cloud-no-busy = Quill Cloud-ek ezin du orain erantzun
quillcore-cloud-no-eu = Europar Batasuneko inork ezin du orain erantzun
quillcore-cloud-no-allow = Erantzun dezakeenarentzat zure baimena falta da
quillcore-cloud-no-long = Galdera ez da sartzen
quillcore-cloud-no-model = Aukera hori ez da jada existitzen
quillcore-cloud-no-refused = Quill Cloud-ek ezin izan du galdera honekin
quillcore-cloud-no-cut = Erantzuna eten da
quillcore-cloud-signed-out = Sartu Folio Cloud-en Quill Cloud erabiltzeko
quillcore-cloud-offline = Ezin izan da Quill Cloud-era iritsi
quillcore-cloud-none = Tintarik gabe
quillcore-cloud-left = { $n ->
    [one] Tinta tanta 1 geratzen da
   *[other] { $shown } tinta tanta geratzen dira
}
quillcore-cloud-left-today = { $n ->
    [one] Erantzun 1 geratzen da gaur
   *[other] { $n } erantzun geratzen dira gaur
}
quillcore-cloud-more = { $date }: beste { $n } izango dituzu.
quillcore-cloud-home = Zure zerbitzarian
quillcore-cloud-eu = Europar Batasuna
quillcore-cloud-out-eu = EBtik kanpo
quillcore-cloud-keeps-nothing = ez du ezer gordetzen
quillcore-cloud-keeps-some = denbora batez gorde dezake
quillcore-cloud-not-sent = Zure galdera ez da bidali.
quillcore-pictures-cost = { $n ->
    [one] tanta 1
   *[other] { $shown } tanta
 } · geratzen dira: { $left }
quillcore-pictures-stopping = { $n ->
    [one] Gelditzen baduzu, berdin gastatzen du bere tanta.
   *[other] Gelditzen baduzu, berdin gastatzen ditu bere { $shown } tantak.
 }
quillcore-pictures-drops = { $n ->
    [one] tanta 1
   *[other] { $shown } tanta
 }
quillcore-pictures-no-limit = Mugarik gabe
quillcore-pictures-no-model = Gako honek ez du marrazten duen eredurik.
quillcore-tools-picture = Irudi bat prestatzen

# -- Asistente --
quillcore-reach-other = Beste aplikazio bat
quillcore-reach-nobody = Pertsonaren izena falta da
quillcore-web-ask = Interneten bilatuko dut?
quillcore-web-ask-page = Orri hau irekiko dut?
quillcore-web-ask-note = Bilatzen dena bakarrik bidaltzen da.
quillcore-web-ask-note-city = Bilatzen dena eta hiria bakarrik bidaltzen dira.
