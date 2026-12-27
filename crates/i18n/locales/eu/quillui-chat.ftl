# Quill: interfaz.

quillui-chat-temp-banner = Aldi baterakoa: ez da gordetzen ez memoria erabiltzen, eta ixtean ezabatzen da.
quillui-chat-handoff = Paneletik jarraitua, «{ $title }» orriaren ondoan. Orria da oraindik testuingurua.
quillui-chat-handoff-drop = Kendu orria
quillui-chat-handoff-drop-tip = Galdetu koaderno osoari, orri hau testuinguru gisa gabe
quillui-chat-open-notebook = Ireki koaderno bat
quillui-chat-open-notebook-desc = Quillek irekitako koadernoari buruz erantzuten du.
quillui-chat-locked = Koadernoa blokeatuta dago
quillui-chat-locked-desc = Desblokeatu galdetzeko. Quillek ez du ezer irakurtzen blokeatuta dagoen bitartean.
quillui-chat-turn-on = Piztu Quill
quillui-chat-off = Quill itzalita dago
quillui-chat-off-desc = Quill itzalita dagoela, ez da eredurik kargatzen ez koadernoa indexatzen.
quillui-chat-gate-engine = Erabili ordenagailu honetako bat
quillui-chat-gate-server = Ollama edo LM Studio
quillui-chat-gate-key = Erabili nire gakoa
quillui-chat-needs-model = Quillek eredu bat behar du
quillui-chat-needs-model-desc = Aukeratu zerekin pentsatzen duen: ordenagailu honetako eredu bat (pribatua, ezer instalatu gabe) edo hornitzaile baten zure gakoa.
quillui-chat-needs-key-desc = Aukeratu hornitzaile bat eta jarri zure gakoa.
quillui-chat-hello = Zertan lagunduko dizut?
quillui-chat-ask-anything = Galdetu nahi duzuna «{ $name }» koadernoari buruz. Quillek zure orrietan, zereginetan, bileretan eta gertaeretan bilatzen du, eta nondik atera duen esaten dizu.
quillui-chat-preparing = Erantzuna prestatzen…
quillui-chat-no-sources = Quillek koadernoan dagoenarekin baino ez du erantzuten. Saiatu beste hitz batzuekin edo gehitu oharra.
quillui-chat-cut = Erantzuna eten egin da: eredua luzera-mugara iritsi da.
quillui-chat-stopped = Geldituta. Galdetzen jarraitu dezakezu.
quillui-chat-web-opens = Nabigatzailean irekitzen da.
quillui-chat-save-as-page = Gorde orri gisa
quillui-chat-google-suggest = Google-ren bilaketa-iradokizuna. Nabigatzailean irekitzen da.
quillui-chat-with-image = irudiarekin
quillui-chat-with-images = irudiekin
quillui-chat-and-what = eta { $what }
quillui-chat-used-apps = Beste aplikazio batzuk erabili ditu: { $apps }
quillui-chat-left-what = Ordenagailutik atera da: { $what }
quillui-chat-web-search = { $engines } bilaketa
quillui-chat-web-pages = { $count ->
        [one] web-orri 1
       *[other] { $count } web-orri
    }
quillui-chat-join-2 = { $a } eta { $b }
quillui-chat-eg-who-local = { $provider } ordenagailu honetan
quillui-chat-eg-who-network = zure sareko zerbitzari bat ({ $host })
quillui-chat-eg-via = Hona joan da: { $host }, zuk jarritako helbidea, ez { $provider } hornitzailearen ofiziala.
quillui-chat-eg-sent-summary = Zure galdera, elkarrizketa honetako azkenak eta aurrekoen laburpen bat.
quillui-chat-eg-sent-all = Zure galdera eta elkarrizketa honetako aurrekoak.
quillui-chat-eg-compacted = Sar zedin, aurretik { $n } mezu zaharrenak bidali dizkio laburtzeko.
quillui-chat-eg-passages = { $count ->
        [0] Koadernoko zatirik ez (ez du horri buruz ezer aurkitu).
        [one] Koaderno honetako zati 1.
       *[other] Koaderno honetako { $count } zati, ez koaderno osoa.
    }
quillui-chat-eg-open-page = Irekitako orriaren zati bat.
quillui-chat-eg-attached = { $count ->
        [one] Gehitu zenuen orriaren zati bat.
       *[other] Gehitu zenituen { $count } orrien zati bat.
    }
quillui-chat-eg-images = { $count ->
        [one] Erantsi zenuen irudia.
       *[other] Erantsi zenituen { $count } irudiak.
    }
quillui-chat-eg-read = { $count ->
        [0] Galdera ez da bertatik atera.
        [one] Galdera eta irakurri duen zatia ez dira bertatik atera.
       *[other] Galdera eta irakurri dituen { $count } zatiak ez dira bertatik atera.
    }
quillui-chat-eg-local-ran = Eredua ({ $model }) ordenagailu honetan exekutatu da. { $read }
quillui-chat-eg-model-local = lokala
quillui-chat-eg-ext-remote = { $aside ->
        [yes] Eta, horrez gain, bidaltzen utzi zenuena ({ $names }; urruneko zerbitzariak).
       *[no] Bidaltzen utzi zenuena ({ $names }; urruneko zerbitzariak).
    }
quillui-chat-eg-ext-local = { $aside ->
        [yes] Eta, horrez gain, bidaltzen utzi zenuena ({ $names }; ordenagailu honetako programak, beren kabuz internetera konekta daitezkeenak).
       *[no] Bidaltzen utzi zenuena ({ $names }; ordenagailu honetako programak, beren kabuz internetera konekta daitezkeenak).
    }
quillui-chat-eg-search = { $aside ->
        [yes] Eta, horrez gain, Quillek bilatutako hitzak, aukeratu zenuen bilatzailera ({ $engines }).
       *[no] Quillek bilatutako hitzak, aukeratu zenuen bilatzailera ({ $engines }).
    }
quillui-chat-eg-web-pages = { $count ->
        [one] Quillek irakurri duen web-orriaren eskaera (helbidea soilik; ez da zureak ezer bidaltzen).
       *[other] Quillek irakurri dituen { $count } web-orrien eskaerak (helbideak soilik; ez da zureak ezer bidaltzen).
    }
quillui-chat-eg-title-left = Zer atera den ({ $who }):
quillui-chat-eg-title = Zer atera den:
quillui-chat-eg-foot = Eredua: { $model }. Koadernoaren indizea ordenagailu honetan egin da; ez da bidali.
quillui-chat-prov-embedded = Folioren motorra
quillui-chat-prov-fake = Probako hornitzailea
quillui-chat-prov-unknown = Hornitzaile ezezaguna
quillui-chat-egress-local = Dena ordenagailu honetan geratu da
quillui-chat-egress-left = Ordenagailutik kanpora: { $who }
quillui-chat-err-use-global = Erabili Global eskualdea
quillui-chat-err-change-key = Aldatu gakoa
quillui-chat-err-rejected-key = { $name }: gakoa ukatu du
quillui-chat-err-sign-in = Hasi saioa
quillui-chat-err-copilot-signed-out = GitHub Copilotek ez du saiorik hasita
quillui-chat-err-copilot-signed-out-body = Hasi saioa zure GitHub kontuarekin eta galdetu berriro.
quillui-chat-err-check-copilot = Egiaztatu Copilot
quillui-chat-err-copilot = Ezin izan da GitHub Copilot erabili
quillui-chat-err-key-body = Gakoa falta da, ez da baliozkoa edo ez du jada baimenik. Aldatu eta saiatu berriro.
quillui-chat-err-another-model = Beste eredu bat
quillui-chat-err-no-response = { $name }: ez du erantzuten
quillui-chat-err-no-response-body = Irekita dago? Quillek hemen bilatzen du: { $host }.
quillui-chat-err-offline = Ez dago konexiorik
quillui-chat-err-offline-body = { $name }: ezin izan da iritsi. Egiaztatu internet-konexioa. Ordenagailu honetako eredu batekin, Quillek konexiorik gabe funtzionatzen du.
quillui-chat-err-choose-other = Aukeratu beste eredu bat
quillui-chat-err-model-missing = Eredua falta da
quillui-chat-err-model-missing-body = { $name }: ez du eredu hori.
quillui-chat-err-model-missing-named = { $name }: ez du «{ $model }» eredua.
quillui-chat-err-choose-model = Aukeratu eredu bat
quillui-chat-err-quill-settings = Quillen ezarpenak
quillui-chat-err-engine = Folioren motorrak huts egin du
quillui-chat-err-engine-body = Ezin izan da eredua ordenagailu honetan kargatu edo exekutatu.
quillui-chat-err-wait = { $name }: itxaroteko eskatzen du
quillui-chat-err-wait-body = Zure kontuaren eskaera- edo gastu-mugara iritsi zara. Saiatu pixka bat barru.
quillui-chat-err-compact = Trinkotu orain
quillui-chat-err-new-chat = Elkarrizketa berria
quillui-chat-err-too-big = Ez da ereduan sartzen
quillui-chat-err-cancelled = Bertan behera utzita
quillui-chat-err-ask-again = Galdetu berriro
quillui-chat-err-unfinished = Erantzuna ez da amaitu
quillui-chat-err-returned = { $name }: errore bat itzuli du
quillui-chat-err-returned-body = Ezin izan dio galdera honi erantzun.
quillui-chat-send-busy = Quill beste elkarrizketa batean erantzuten amaitzen ari da
quillui-chat-stop = Gelditu
quillui-chat-send-tip = Galdetu (Sartu). Maius+Sartu: beste lerro bat
quillui-chat-open-label = Irekita
quillui-chat-open-remove-tip = Kendu irekitako orria: galdetu hura gabe
quillui-chat-notebook = Koadernoa
quillui-chat-page-remove-tip = Kendu orri hau elkarrizketatik
quillui-chat-dict-stop-tip = Gelditu eta idatzi esandakoa (Esc)
quillui-chat-dict-transcribing = Zure ordenagailuan transkribatzen…
quillui-chat-dict-tip = Diktatu: zure ordenagailuan transkribatzen da eta ez da bere kabuz bidaltzen
quillui-chat-attach-tip = Erantsi irudi bat edo orri bat
quillui-chat-mention-tip = Gehitu orri bat (@)
quillui-chat-temporary = Aldi baterakoa
quillui-chat-foot-pages = { $count ->
        [one] orri 1
       *[other] { $count } orri
    }
quillui-chat-foot-images = { $count ->
        [one] irudi 1
       *[other] { $count } irudi
    }
quillui-chat-foot-rest = { $parts } · eta koadernoaren gainerakoa
quillui-chat-foot-recording = Bilera bat grabatzen: indizea zain dago
quillui-chat-download = Deskargatu
quillui-chat-preparing-img = Prestatzen…
quillui-chat-view-larger = Ikusi handiago
quillui-chat-remove-image = Kendu irudia
quillui-chat-open-page = Ireki orria
quillui-chat-ghost-tip = Gehitu irekitako orria testuinguru gisa
quillui-chat-ghost-label = Irekitako orria · klik gehitzeko
quillui-chat-dict-listening = { $clock } · Entzuten… zure ordenagailuan transkribatzen da
quillui-chat-vision-yes = Itsatsi edo arrastatu ere egin dezakezu
quillui-chat-vision-downloading = Ikusmen-atala deskargatzen ({ $mb } MB)…
quillui-chat-vision-download = Deskargatu lehenik ikusmen-atala ({ $mb } MB)
quillui-chat-menu-image = Irudia…
quillui-chat-menu-page = Orria…
quillui-chat-menu-page-sub = Bilatu koadernoan
quillui-chat-menu-open-page = Irekitako orria
quillui-chat-pages-head = ORRIAK
quillui-chat-pages-searching = Orriak bilatzen…
quillui-chat-pages-none = Ez dago izen hori duen orririk
quillui-chat-pick-open-path = { $path } · irekita
quillui-chat-key-enter = Sartu
quillui-chat-viewer-hint = { $label } · { $w }×{ $h } · klik edo Esc ixteko

# Plan (quill/plan_view.rs)
quillui-chat-plan = Plana
quillui-chat-plan-tip = Quillek urratsak proposatzen ditu ezer ukitu aurretik
quillui-chat-plan-done = Plana eginda
quillui-chat-plan-dropped = Plana baztertuta
quillui-chat-plan-halted = Plana erdizka
quillui-chat-plan-steps = { $count ->
    [one] Urrats 1
   *[other] { $count } urrats
}
quillui-chat-plan-at = { $at }/{ $count }
quillui-chat-plan-change = Eskatu aldaketa bat…
quillui-chat-plan-go = Egin
quillui-chat-plan-resume = Jarraitu
quillui-chat-plan-back = Berreskuratu
quillui-chat-plan-go-question = Egin plana
quillui-chat-plan-small = Eredu honek ezin du koadernoa aldatu. Aukeratu beste bat plana egiteko.
quillui-chat-plan-drop = Baztertu

# Flujos (quill/flows_view.rs)
quillui-chat-flows = Fluxuak
quillui-chat-flows-none = Klik batekin abiarazten diren gordetako eskaerak.
quillui-chat-flow-new = Berria
quillui-chat-flow-name = Izena
quillui-chat-flow-prompt = Zer egin behar duen. Idatzi giltzen artean, {"{{"}horrela{"}}"}, aldi bakoitzean aldatzen dena.
quillui-chat-flow-plan = Erakutsi plana aurretik
quillui-chat-flow-deleted = «{ $name }» ezabatuta
quillui-chat-flow-add = Gehitu
quillui-chat-flow-edit = Editatu
quillui-chat-flow-go = Abiarazi
quillui-chat-flow-start = Hasi
quillui-chat-flow-from = Gorde fluxu gisa
quillui-chat-flow-word-person = pertsona
quillui-chat-flow-word-language = hizkuntza
quillui-chat-flow-week = Asteko laburpena
quillui-chat-flow-week-prompt = Berrikusi azken zazpi egunetako nire zereginak eta orriak, eta sortu orri bat egindakoarekin eta egiteke dagoenarekin.
quillui-chat-flow-minutes = Akta:
quillui-chat-flow-minutes-prompt = Idatzi irekitako bileraren akta (hartzailea: { $person }): erabakiak, zereginak eta datak.
quillui-chat-flow-translate = Itzuli orria
quillui-chat-flow-translate-prompt = Itzuli irekitako orria hizkuntza honetara ({ $language }), orri berri batean, formatu berarekin.
quillui-chat-thinking = Pentsatzen…
quillui-chat-thought = Pentsamendua
quillui-chat-plan-tools-off = Quillen tresnak itzalita daude. Piztu itzazu Ezarpenak › Quill atalean plana egiteko.
