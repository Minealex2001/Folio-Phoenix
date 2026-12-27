# Quill: interfaz.

quillui-chat-temp-banner = Temporary: memory isn’t saved or used, and it’s deleted when you close it.
quillui-chat-handoff = Continued from the panel, next to “{ $title }”. The page is still the context.
quillui-chat-handoff-drop = Remove the page
quillui-chat-handoff-drop-tip = Ask the whole notebook, without this page as context
quillui-chat-open-notebook = Open a notebook
quillui-chat-open-notebook-desc = Quill answers about the open notebook.
quillui-chat-locked = The notebook is locked
quillui-chat-locked-desc = Unlock it to ask. Quill reads nothing while it’s locked.
quillui-chat-turn-on = Turn on Quill
quillui-chat-off = Quill is off
quillui-chat-off-desc = While Quill is off, no model is loaded and the notebook isn’t indexed.
quillui-chat-gate-engine = Use one on this computer
quillui-chat-gate-server = Ollama or LM Studio
quillui-chat-gate-key = Use my key
quillui-chat-needs-model = Quill needs a model
quillui-chat-needs-model-desc = Choose what it thinks with: a model on this computer (private, nothing to install) or your own key from a provider.
quillui-chat-needs-key-desc = Choose a provider and add your key.
quillui-chat-hello = How can I help?
quillui-chat-ask-anything = Ask anything about “{ $name }”. Quill searches your pages, tasks, meetings and events, and tells you where it got it.
quillui-chat-preparing = Preparing the answer…
quillui-chat-no-sources = Quill only answers with what’s in the notebook. Try other words or add the note.
quillui-chat-cut = The answer was cut off: the model reached its length limit.
quillui-chat-stopped = Stopped. You can keep asking.
quillui-chat-web-opens = Opens in the browser.
quillui-chat-save-as-page = Save as page
quillui-chat-google-suggest = Google search suggestion. Opens in the browser.
quillui-chat-with-image = with the image
quillui-chat-with-images = with the images
quillui-chat-and-what = and { $what }
quillui-chat-used-apps = Used other apps: { $apps }
quillui-chat-left-what = Left this computer: { $what }
quillui-chat-web-search = the search on { $engines }
quillui-chat-web-pages = { $count ->
        [one] 1 web page
       *[other] { $count } web pages
    }
quillui-chat-join-2 = { $a } and { $b }
quillui-chat-eg-who-local = { $provider } on this computer
quillui-chat-eg-who-network = a server on your network ({ $host })
quillui-chat-eg-via = It went to { $host }, an address you set instead of { $provider }’s official one.
quillui-chat-eg-sent-summary = Your question, the latest ones in this conversation and a summary of the earlier ones.
quillui-chat-eg-sent-all = Your question and the earlier ones in this conversation.
quillui-chat-eg-compacted = To make it fit, it first sent the { $n } oldest messages to be summarized.
quillui-chat-eg-passages = { $count ->
        [0] No excerpts from the notebook (it found nothing about it).
        [one] 1 excerpt from this notebook.
       *[other] { $count } excerpts from this notebook, not the whole notebook.
    }
quillui-chat-eg-open-page = Part of the open page.
quillui-chat-eg-attached = { $count ->
        [one] Part of the page you added.
       *[other] Part of the { $count } pages you added.
    }
quillui-chat-eg-images = { $count ->
        [one] The image you attached.
       *[other] The { $count } images you attached.
    }
quillui-chat-eg-read = { $count ->
        [0] The question never left it.
        [one] The question and the excerpt it read never left it.
       *[other] The question and the { $count } excerpts it read never left it.
    }
quillui-chat-eg-local-ran = The model ({ $model }) ran on this computer. { $read }
quillui-chat-eg-model-local = local
quillui-chat-eg-ext-remote = { $aside ->
        [yes] Plus what you allowed to be sent to { $names } (remote servers).
       *[no] What you allowed to be sent to { $names } (remote servers).
    }
quillui-chat-eg-ext-local = { $aside ->
        [yes] Plus what you allowed to be sent to { $names } (programs on this computer, which may connect to the internet on their own).
       *[no] What you allowed to be sent to { $names } (programs on this computer, which may connect to the internet on their own).
    }
quillui-chat-eg-search = { $aside ->
        [yes] Plus the words Quill searched for, sent to { $engines } (the search engine you chose).
       *[no] The words Quill searched for, sent to { $engines } (the search engine you chose).
    }
quillui-chat-eg-web-pages = { $count ->
        [one] The request for 1 web page Quill read (only its address; nothing of yours is sent).
       *[other] The requests for { $count } web pages Quill read (only their addresses; nothing of yours is sent).
    }
quillui-chat-eg-title-left = What left, to { $who }:
quillui-chat-eg-title = What left:
quillui-chat-eg-foot = Model: { $model }. The notebook index was built on this computer; it wasn’t sent.
quillui-chat-prov-embedded = The Folio engine
quillui-chat-prov-fake = The test provider
quillui-chat-prov-unknown = An unknown provider
quillui-chat-egress-local = Everything stayed on this computer
quillui-chat-egress-left = Left this computer: { $who }
quillui-chat-err-use-global = Use the Global region
quillui-chat-err-change-key = Change the key
quillui-chat-err-rejected-key = { $name } rejected the key
quillui-chat-err-sign-in = Sign in
quillui-chat-err-copilot-signed-out = GitHub Copilot isn’t signed in
quillui-chat-err-copilot-signed-out-body = Sign in with your GitHub account and ask again.
quillui-chat-err-check-copilot = Check Copilot
quillui-chat-err-copilot = Couldn’t use GitHub Copilot
quillui-chat-err-key-body = The key is missing, invalid or no longer has permission. Change it and try again.
quillui-chat-err-another-model = Another model
quillui-chat-err-no-response = { $name } isn’t responding
quillui-chat-err-no-response-body = Is it running? Quill looks for it at { $host }.
quillui-chat-err-offline = No connection
quillui-chat-err-offline-body = Couldn’t reach { $name }. Check your internet connection. With a model on this computer, Quill works without it.
quillui-chat-err-choose-other = Choose another model
quillui-chat-err-model-missing = Model missing
quillui-chat-err-model-missing-body = { $name } doesn’t have that model.
quillui-chat-err-model-missing-named = { $name } doesn’t have the model “{ $model }”.
quillui-chat-err-choose-model = Choose a model
quillui-chat-err-quill-settings = Quill settings
quillui-chat-err-engine = The Folio engine failed
quillui-chat-err-engine-body = Couldn’t load or run the model on this computer.
quillui-chat-err-wait = { $name } asks you to wait
quillui-chat-err-wait-body = You’ve reached your account’s request or spending limit. Try again in a while.
quillui-chat-err-compact = Compact now
quillui-chat-err-new-chat = New conversation
quillui-chat-err-too-big = Doesn’t fit in the model
quillui-chat-err-cancelled = Cancelled
quillui-chat-err-ask-again = Ask again
quillui-chat-err-unfinished = The answer didn’t finish
quillui-chat-err-returned = { $name } returned an error
quillui-chat-err-returned-body = It couldn’t answer this question.
quillui-chat-send-busy = Quill is finishing an answer in another conversation
quillui-chat-stop = Stop
quillui-chat-send-tip = Ask (Enter). Shift+Enter: new line
quillui-chat-open-label = Open
quillui-chat-open-remove-tip = Remove the open page: ask without it
quillui-chat-notebook = Notebook
quillui-chat-page-remove-tip = Remove this page from the conversation
quillui-chat-dict-stop-tip = Stop and write what you dictated (Esc)
quillui-chat-dict-transcribing = Transcribing on your computer…
quillui-chat-dict-tip = Dictate: transcribed on your computer and not sent automatically
quillui-chat-attach-tip = Attach an image or a page
quillui-chat-mention-tip = Add a page (@)
quillui-chat-temporary = Temporary
quillui-chat-foot-pages = { $count ->
        [one] 1 page
       *[other] { $count } pages
    }
quillui-chat-foot-images = { $count ->
        [one] 1 image
       *[other] { $count } images
    }
quillui-chat-foot-rest = { $parts } · and the rest of the notebook
quillui-chat-foot-recording = Recording a meeting: indexing is waiting
quillui-chat-download = Download
quillui-chat-preparing-img = Preparing…
quillui-chat-view-larger = View larger
quillui-chat-remove-image = Remove image
quillui-chat-open-page = Open page
quillui-chat-ghost-tip = Add the open page as context
quillui-chat-ghost-label = Open page · click to add
quillui-chat-dict-listening = { $clock } · Listening… transcribed on your computer
quillui-chat-vision-yes = You can also paste or drag it
quillui-chat-vision-downloading = Downloading the vision component ({ $mb } MB)…
quillui-chat-vision-download = Download the vision component first ({ $mb } MB)
quillui-chat-menu-image = Image…
quillui-chat-menu-page = Page…
quillui-chat-menu-page-sub = Search the notebook
quillui-chat-menu-open-page = Open page
quillui-chat-pages-head = PAGES
quillui-chat-pages-searching = Searching pages…
quillui-chat-pages-none = No page has that name
quillui-chat-pick-open-path = { $path } · open
quillui-chat-key-enter = Enter
quillui-chat-viewer-hint = { $label } · { $w }×{ $h } · click or Esc to close

# Plan (quill/plan_view.rs)
quillui-chat-plan = Plan
quillui-chat-plan-tip = Quill proposes the steps before touching anything
quillui-chat-plan-done = Plan done
quillui-chat-plan-dropped = Plan discarded
quillui-chat-plan-halted = Plan stopped halfway
quillui-chat-plan-steps = { $count ->
    [one] 1 step
   *[other] { $count } steps
}
quillui-chat-plan-at = { $at } of { $count }
quillui-chat-plan-change = Ask for a change…
quillui-chat-plan-go = Do it
quillui-chat-plan-resume = Go on
quillui-chat-plan-back = Bring back
quillui-chat-plan-go-question = Carry out the plan
quillui-chat-plan-small = This model can’t change the notebook. Choose another one to carry out the plan.
quillui-chat-plan-drop = Discard

# Flujos (quill/flows_view.rs)
quillui-chat-flows = Flows
quillui-chat-flows-none = Saved requests you launch with one click.
quillui-chat-flow-new = New
quillui-chat-flow-name = Name
quillui-chat-flow-prompt = What it has to do. Write between braces, {"{{"}like this{"}}"}, what changes each time.
quillui-chat-flow-plan = Show the plan first
quillui-chat-flow-deleted = “{ $name }” deleted
quillui-chat-flow-add = Add
quillui-chat-flow-edit = Edit
quillui-chat-flow-go = Launch
quillui-chat-flow-start = Start
quillui-chat-flow-from = Save as a flow
quillui-chat-flow-word-person = person
quillui-chat-flow-word-language = language
quillui-chat-flow-week = Summary of the week
quillui-chat-flow-week-prompt = Go over my tasks and pages of the last seven days and create a page with what is done and what is pending.
quillui-chat-flow-minutes = Minutes for
quillui-chat-flow-minutes-prompt = Write the minutes of the open meeting for { $person }: decisions, tasks and dates.
quillui-chat-flow-translate = Translate the page
quillui-chat-flow-translate-prompt = Translate the open page into { $language } in a new page, with the same format.
quillui-chat-thinking = Thinking…
quillui-chat-thought = Thinking
quillui-chat-plan-tools-off = Quill’s tools are off. Turn them on in Settings › Quill to carry out the plan.
