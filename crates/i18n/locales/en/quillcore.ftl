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
