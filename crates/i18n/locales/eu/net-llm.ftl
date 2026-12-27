# Quill: proveedores, motor propio, descargas y recomendaciones de hardware (crates/llm).

net-llm-provider-embedded = Folio motorra
net-llm-provider-fake = Probako hornitzailea
net-llm-search-gemini = Google (Gemini bidez)
net-llm-search-claude = Claude-ren bilaketa
net-llm-search-fake = probako bilaketa

# GitHub Copilot (ACP)
net-llm-copilot-not-installed = Ez dut GitHub Copilot CLI aurkitzen ordenagailu honetan. Instalatu eta saiatu berriro.
net-llm-copilot-not-signed-in = GitHub Copilotek ez du saiorik hasita ordenagailu honetan. Hasi saioa hemen: Ezarpenak › Quill.
net-llm-copilot-slow = GitHub Copilotek denbora gehiegi behar izan du erantzuteko.
net-llm-copilot-no-tools = Copilot Quillen tresnarik gabe erantzuten ari da.
net-llm-copilot-refused = GitHub Copilotek ez du galdera honi erantzun nahi izan.
net-llm-copilot-tempdir = Ezin izan da Copiloterako aldi baterako karpeta prestatu.
net-llm-copilot-cannot-open = Ezin izan da GitHub Copilot CLI ireki.
net-llm-copilot-no-node = GitHub Copilot CLI ezin izan da abiarazi: ez du Node.js 22 edo berriagoa aurkitzen. Instalatu Node.js edo instalatu Copilot CLI Homebrew bidez («brew install --cask copilot-cli») eta saiatu berriro.
net-llm-copilot-too-old = Zure Copilot CLI zaharregia da Foliorentzat. Eguneratu eta saiatu berriro.
net-llm-copilot-closed = GitHub Copilot CLI itxi egin da erantzun gabe.
net-llm-copilot-garbled = GitHub Copilotek Foliok ulertzen ez duen zerbait erantzun du.
net-llm-copilot-rate-limit = GitHub Copilotek itxaroteko eskatzen du: zure kontuaren erabilera-muga gainditu da.
net-llm-copilot-no-model = GitHub Copilotek ez dio eredu hori zure kontuari eskaintzen.
net-llm-copilot-error = GitHub Copilotek errore bat itzuli du.
# Texto que Folio envía a Copilot (las etiquetas de la conversación)
net-llm-acp-user = Erabiltzailea
net-llm-acp-tool-result = Tresna baten emaitza
net-llm-acp-tag-instructions = argibideak
net-llm-acp-tag-conversation = elkarrizketa
net-llm-acp-answer-as-quill = Erantzun Quill bezala, argibide hauek eskatzen dutena bakarrik eta tresnarik erabili gabe.

# Motor de Folio (llama-server)
net-llm-engine-worker-missing = Quillen motorra ez dago instalatuta: folio-llm-worker falta da Folioren ondoan.
net-llm-engine-no-folder = Ez da Folioren karpeta aurkitzen.
net-llm-engine-not-responding = Folio motorrak ez du erantzuten.
net-llm-engine-bad-order = Motorrerako agindu baliogabea.
net-llm-engine-other-model = Beste eredu bat eskatu da hau kargatzen ari zela.
net-llm-engine-stopped = Folio motorra gelditu egin da eredua kargatzean.
net-llm-engine-garbled = Folio motorrak ulertzen ez den zerbait erantzun du.
net-llm-engine-chat-not-loaded = Txat-eredua ez dago kargatuta.
net-llm-engine-wrong-version = Folio motorra beste bertsio batekoa da. Instalatu Folio berriro.
net-llm-engine-rejected = Folio motorrak eskaera baztertu du.
net-llm-engine-not-embedding = Eredu horrek ez du esanahiaren araberako bilaketarako balio.
net-llm-engine-chunk-too-long = Zati bat luzeegia da bilaketa-eredurako.
net-llm-engine-search-rejected = Bilaketa-ereduak eskaera baztertu du.
net-llm-engine-search-error = Bilaketa-ereduak errore bat eman du.
net-llm-engine-search-garbled = Bilaketa-ereduak ulertzen ez den zerbait erantzun du.
net-llm-engine-search-vectors = Bilaketa-ereduak bat ez datozen bektoreak itzuli ditu.
net-llm-worker-server-missing = Folio motorra (llama-server) falta da. Instalatu Folio berriro.
net-llm-worker-model-missing = Ez da ereduaren fitxategia aurkitzen. Deskargatu berriro.
net-llm-worker-out-of-memory = Ez dago memoria nahikorik eredu honetarako. Probatu arinago bat edo itxi beste aplikazio batzuk.
net-llm-worker-bad-model = Ereduaren fitxategia hondatuta dago edo motor honek ez du onartzen. Deskargatu berriro.
net-llm-worker-gpu = Txartel grafikoak errore bat eman du eredua kargatzean. Saiatu bere kontrolatzailea eguneratzen.
net-llm-worker-timeout = Ereduak denbora gehiegi behar izan du kargatzeko.
net-llm-worker-spawn = Ezin izan da Folio motorra abiarazi.
net-llm-worker-other = Folio motorra itxi egin da eredua kargatzean.

# Proveedores en la nube y servidores locales
net-llm-provider-timeout = { $label }: ez du garaiz erantzun.
net-llm-provider-cut = { $label } zerbitzuarekiko konexioa eten da erantzuna amaitu aurretik.
net-llm-provider-garbled = { $label }: ulertzen ez den erantzun bat itzuli du.
net-llm-provider-no-tools = { $label } zerbitzuko «{ $model }» ereduak ezin du tresnarik erabili.
net-llm-provider-bad-key = Gakoa ez da baliozkoa edo ez du baimenik.
net-llm-provider-no-credit = { $label }: ez du erantzungo kontuak saldoa edo ordainketa konfiguratuta izan arte.
net-llm-provider-rate-limit = Hornitzaileak eskaerak mugatzen ditu; saiatu pixka bat geroago.
net-llm-provider-context = Galdera eta iturriak ez dira ereduaren testuinguruan sartzen.
net-llm-provider-no-model = «{ $model }» eredua ez dago erabilgarri hemen: { $label }.
net-llm-provider-busy = { $label }: gainezka dago; saiatu pixka bat geroago.
net-llm-provider-server-error = { $label }: errore bat itzuli du (HTTP { $status }).
net-llm-provider-bad-request = { $label }: eskaera baztertu du (HTTP { $status }).
net-llm-provider-cannot-connect = Ezin izan da { $label } zerbitzuarekin konektatu.
net-llm-provider-request-failed = Ezin izan da eskaera hasi.
net-llm-provider-request-ended = Eskaera ustekabean amaitu da.
net-llm-provider-out-of-resources = { $label }: baliabiderik gabe geratu da eta erantzuna eten du; saiatu pixka bat geroago.
net-llm-gemini-blocked = Gemini-k galdera blokeatu du.
net-llm-gemini-malformed = Gemini-k gaizki osatutako tresna-dei bat prestatu du.
net-llm-gemini-refused = Gemini-k ez du galdera honi erantzun nahi izan.

# Descarga e importación de modelos
net-llm-dl-bad-size = Fitxategiak ez du { $name } ereduaren tamaina ({ $len } byte ditu eta { $expected } izan behar lituzke): osatu gabe dago edo beste bertsio bat da.
net-llm-dl-bad-hash = Fitxategia ez dator bat { $name } ereduaren SHA-256 hatz-markarekin: ez da eredu ofiziala edo hondatuta dago. Ez da kopiatu.
net-llm-dl-no-space = Ez dago lekurik: { $need } MB behar dira eta { $free } MB geratzen dira.
net-llm-dl-cannot-read = Ezin da fitxategia irakurri: { $why }
net-llm-dl-cannot-create-dir = Ezin da ereduen karpeta sortu: { $why }
net-llm-dl-cannot-write-dir = Ezin da ereduen karpetan idatzi: { $why }
net-llm-dl-cannot-save = Ezin izan da eredua gorde: { $why }
net-llm-dl-cannot-copy = Ezin izan da eredua kopiatu: { $why }
net-llm-dl-cannot-read-downloaded = Ezin izan da deskargatutako eredua irakurri: { $why }
net-llm-dl-bad-checksum = Deskargatutako fitxategia ez dator bat bere kontrol-batuketarekin; ezabatu egin da.
net-llm-dl-offline = Ereduen zerbitzariarekin konexiorik gabe: { $why }
net-llm-dl-server-status = Ereduen zerbitzariaren erantzuna: { $status }
net-llm-dl-cut = Deskarga eten da: { $why }
net-llm-dl-cut-at = Deskarga eten da: { $at } / { $total } byte

# Catálogo de modelos
net-llm-model-gemma-4-12b-it-q4-0 = Tresnekin onena; 10 GB libre dituen txartel grafikoa
net-llm-model-qwen3-5-4b-q4-k-m = Arina eta azkarra; 6 GB libre dituen txartel grafikoa
net-llm-model-gpt-oss-20b-mxfp4 = Handia; 16 GB-ko txartelak eta bilerarik grabatu gabe
net-llm-model-qwen3-5-0-8b-q8-0 = Gutxienekoa, probetarako; ez du ekintzetarako balio
net-llm-model-embeddinggemma-2-q8-0 = Esanahiaren araberako bilaketa (gomendatua)
net-llm-model-qwen3-embedding-0-6b-q8-0 = Esanahiaren araberako bilaketa (alternatiba)
net-llm-model-vision-label = Ereduak irudiak ikus ditzan
net-llm-model-vision-name = { $model } ereduaren ikusmena

# Recomendaciones según el equipo
net-llm-hw-gpu-word-unified = grafikorako memoria
net-llm-hw-gpu-word-dedicated = memoria libre txartel grafikoan
net-llm-hw-fits = { $mem } { $what }: { $model } osorik sartzen da.
net-llm-hw-ram-only = { $mem } ordenagailuko memoria.
net-llm-hw-mem-of = { $mem } { $what }.
net-llm-hw-no-gpu-unified = { $mem } memoriarekin ez da grafikorako nahikorik geratzen
net-llm-hw-no-gpu = Ez dago balio duen txartel grafikorik
net-llm-hw-only = { $mem } { $what } bakarrik
net-llm-hw-no-avx2 = { $why } eta prozesadoreak ez du AVX2: eredua motelegi joango litzateke.
net-llm-hw-background-only = { $why }: prozesadorea memoriaz eta indizeaz arduratu daiteke, ez txataz. Txateatzeko erabili Ollama, LM Studio edo gako bat.
net-llm-hw-cannot = { $why }; prozesadorea erabiltzeko 16 GB memoria behar dira ({ $have } daude).
net-llm-hw-level-max = { $model } ereduak { $max } arte onartzen du.
net-llm-hw-level-gpu = Txartel grafikoak ez du nahikoa memoria libre maila honetarako { $model } ereduarekin.
net-llm-hw-level-pc = Zure ordenagailuak ez du nahikoa memoria libre maila honetarako { $model } ereduarekin.

net-llm-engine-no-reply = Folio motorrak ez du erantzun.
