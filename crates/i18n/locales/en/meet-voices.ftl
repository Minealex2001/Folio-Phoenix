meet-voices-remember-card = Remember the voices I name
meet-voices-remember-card-sub = Only in this notebook, encrypted
meet-voices-remember-pop = Remember this voice
meet-voices-remember-pop-sub = To recognize it in other meetings in this notebook. If you sync it, it goes encrypted and only to your devices.
meet-voices-section = Fills in the names of people you already named in other meetings of this notebook. Each notebook has its own voices.
meet-voices-privacy-title = What’s saved and where.
meet-voices-privacy-body = For each voice, a voiceprint: a list of numbers used to compare it that can’t be played back. It lives inside the notebook and goes in its backups. If you sync the notebook, it goes encrypted to your other devices and nobody else can read it. It isn’t included in exports or used across notebooks.
meet-voices-privacy-biometric = A voiceprint is biometric data: only remember people who agree to it.
meet-voices-privacy-listen = “Listen” uses the audio of their latest meeting while it’s kept; no audio is stored separately.
meet-voices-processing = Voices are compared on this computer.
meet-voices-live = The names of who’s speaking arrive when you stop: that’s when voices are separated and known ones are recognized.
meet-voices-known-one = { $names } recognized by voice
meet-voices-known-many = { $names } recognized
meet-voices-names-and = { $rest } and { $last }
meet-voices-to-confirm = { $count } to confirm
meet-voices-new = { $count ->
        [one] { $count } new voice
       *[other] { $count } new voices
    }
meet-voices-none-to-compare = No voices to compare
meet-voices-turned-on = Recognizing known voices is on: it will be used in upcoming meetings.
meet-voices-named-remembered = It’s now “{ $label }” throughout the meeting. Their voice is remembered in this notebook.
meet-voices-named = It’s now “{ $label }” throughout the meeting.
meet-voices-rejected = It’s “{ $label }” again. Their saved voice doesn’t change.
meet-voices-save-failed = Couldn’t save the voice change.
meet-voices-heard-today = today
meet-voices-heard-yesterday = yesterday
meet-voices-heard-days = { $n } days ago
meet-voices-heard-weeks = { $n } weeks ago
meet-voices-heard-months = { $n } months ago
meet-voices-heard-years = { $n } years ago
meet-voices-stats = { $meetings ->
        [one] { $meetings } meeting
       *[other] { $meetings } meetings
    } · { $min } min of voice
meet-voices-name-placeholder = Name
meet-voices-forgotten = “{ $name }” forgotten.
meet-voices-merged = Merged into “{ $name }”.
meet-voices-sample-missing = Couldn’t play the sample: the audio of their latest meeting is gone.
meet-voices-needs-split = Needs “Separate speakers”: without it all system audio is “Others”.
meet-voices-recognise-desc = If a voice closely matches a saved one, it shows with its name; if it matches somewhat, Folio asks.
meet-voices-recognise = Recognize known voices
meet-voices-on-default = On by default
meet-voices-offer = Offer to remember a voice when naming it
meet-voices-offer-desc = “Remember this voice” is checked when you rename a speaker. When off, it’s unchecked.
meet-voices-attendees = Look among the event’s attendees first
meet-voices-attendees-desc = If the meeting comes from the calendar, compares with its guests first. It mixes up two people with similar voices less.
meet-voices-count-none = No voices
meet-voices-count = { $count ->
        [one] { $count } voice · “{ $nb }”
       *[other] { $count } voices · “{ $nb }”
    }
meet-voices-in-notebook = In this notebook
meet-voices-merge = Merge
meet-voices-forget-all = Forget all
meet-voices-confirm-all = Forget { $what } from “{ $nb }”? Meetings keep the names they have. This can’t be undone.
meet-voices-confirm-all-one = the voice
meet-voices-confirm-all-many = all { $n } voices
meet-voices-pick-two = Pick the two entries that are the same person.
meet-voices-keep = Keep
meet-voices-learning = Learning
meet-voices-heard = Heard: { $when }
meet-voices-stop = Stop
meet-voices-listen = Listen for a few seconds
meet-voices-no-audio = The audio of their meetings is gone
meet-voices-forget-one = Forget { $name }? Their voiceprint is deleted; meetings keep the name.
meet-voices-forget = Forget
meet-voices-m-rename = Rename
meet-voices-m-merge = Merge with another…
meet-voices-m-forget = Forget this voice
meet-voices-empty-title = No voices yet
meet-voices-empty-body = When you name a speaker in a meeting, Folio will offer to remember their voice. It will appear here.
meet-voices-locked = “{ $nb }” is locked
meet-voices-locked-body = Its voices are encrypted with it. Unlock it to see or change them.
meet-voices-unlock = Unlock
meet-voices-open-notebook = Open a notebook to see its voices.
meet-voices-listen-note = “Listen” is off for voices whose audio was deleted (for example, by the “Keep the audio” rule). The voiceprint stays and still recognizes them.
meet-voices-section-title = Known voices
meet-voices-err-read = Couldn’t read this notebook’s voices.
meet-voices-err-save = Couldn’t save the change.
meet-voices-err-play = Can’t play the audio: no sound output is available.
