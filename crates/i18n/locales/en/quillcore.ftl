# Quill (notebook side): dates, memories and loose texts.

# Added after a day: “Monday, December 14, 2026 at 10:30”.
quillcore-day-at = { $day } at { $time }

quillcore-memory-from-chat = from a chat
quillcore-memory-from-note = from the note
quillcore-memory-from-meeting = from the meeting
quillcore-memory-manual = added by hand
quillcore-memory-from = from
quillcore-memory-origin = { $what } “{ $label }”
quillcore-memory-title = Memory { $origin }

# Automatic memory (the instructions to the model are in English in crates/quill/src/memory.rs).

quillcore-memory-store-error = The memory could not be read or saved

# Quill and the web
quillcore-web-searching = Searching the web for “{ $query }”
quillcore-web-reading = Reading { $site }
quillcore-web-reading-page = Reading a web page

# The tool loop
quillcore-agent-no-tools = This model cannot make changes; it can only answer.
quillcore-agent-max-steps = Quill stopped after { $count } rounds of tools without finishing. If needed, ask again with more detail.
quillcore-agent-provider-search = the provider's search
quillcore-embeddings-unexpected = The embeddings model returned an unexpected response

# -- Quill Cloud --
quillcore-cloud-in-eu = { $name } (EU)
quillcore-cloud-at-home = { $name } (on your server)
quillcore-cloud-no-ink = No ink left
quillcore-cloud-no-today = You have no answers left today
quillcore-cloud-no-many = Wait for the other answers to finish
quillcore-cloud-no-busy = Quill Cloud can’t answer right now
quillcore-cloud-no-eu = Nobody in the European Union can answer right now
quillcore-cloud-no-allow = Your permission is missing for who can answer
quillcore-cloud-no-long = The question doesn’t fit
quillcore-cloud-no-model = That option no longer exists
quillcore-cloud-no-refused = Quill Cloud couldn’t handle this question
quillcore-cloud-no-cut = The answer was cut off
quillcore-cloud-signed-out = Sign in to Folio Cloud to use Quill Cloud
quillcore-cloud-offline = Couldn’t reach Quill Cloud
quillcore-cloud-none = Out of ink
quillcore-cloud-left = { $n ->
    [one] 1 drop of ink left
   *[other] { $shown } drops of ink left
}
quillcore-cloud-left-today = { $n ->
    [one] 1 answer left today
   *[other] { $n } answers left today
}
quillcore-cloud-more = You get { $n } more on { $date }.
quillcore-cloud-home = On your server
quillcore-cloud-eu = European Union
quillcore-cloud-out-eu = Outside the EU
quillcore-cloud-keeps-nothing = keeps nothing
quillcore-cloud-keeps-some = may keep it for a while
quillcore-cloud-not-sent = Your question was not sent.
quillcore-pictures-cost = { $n ->
    [one] 1 drop
   *[other] { $shown } drops
 } · { $left } left
quillcore-pictures-stopping = { $n ->
    [one] Stopping it still uses its drop.
   *[other] Stopping it still uses its { $shown } drops.
 }
quillcore-pictures-drops = { $n ->
    [one] 1 drop
   *[other] { $shown } drops
 }
quillcore-pictures-no-limit = No limit
quillcore-pictures-no-model = This key has no model that draws.
quillcore-tools-picture = Preparing a picture

# -- Asistente --
quillcore-reach-other = Another app
quillcore-reach-nobody = The person’s name is missing
quillcore-web-ask = Shall I search the internet?
quillcore-web-ask-page = Shall I open this page?
quillcore-web-ask-note = Only what is searched for is sent.
quillcore-web-ask-note-city = Only what is searched for and the city are sent.
