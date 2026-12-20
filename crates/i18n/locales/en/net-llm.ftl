# Quill: providers, built-in engine, downloads and hardware advice (crates/llm).

net-llm-provider-embedded = Folio engine
net-llm-provider-fake = Test provider
net-llm-search-gemini = Google (via Gemini)
net-llm-search-claude = Claude search
net-llm-search-fake = test search

# GitHub Copilot (ACP)
net-llm-copilot-not-installed = Can't find GitHub Copilot CLI on this computer. Install it and try again.
net-llm-copilot-not-signed-in = GitHub Copilot isn't signed in on this computer. Sign in under Settings › Quill.
net-llm-copilot-slow = GitHub Copilot took too long to respond.
net-llm-copilot-no-tools = Copilot answers without Quill's tools.
net-llm-copilot-refused = GitHub Copilot declined to answer this question.
net-llm-copilot-tempdir = Couldn't prepare a temporary folder for Copilot.
net-llm-copilot-cannot-open = Couldn't open GitHub Copilot CLI.
net-llm-copilot-no-node = GitHub Copilot CLI couldn't start: it can't find Node.js 22 or later. Install Node.js, or install Copilot CLI with Homebrew (“brew install --cask copilot-cli”), and try again.
net-llm-copilot-too-old = Your Copilot CLI is too old for Folio. Update it and try again.
net-llm-copilot-closed = GitHub Copilot CLI closed without answering.
net-llm-copilot-garbled = GitHub Copilot replied with something Folio doesn't understand.
net-llm-copilot-rate-limit = GitHub Copilot asks you to wait: your account's usage limit was reached.
net-llm-copilot-no-model = GitHub Copilot doesn't offer that model to your account.
net-llm-copilot-error = GitHub Copilot returned an error.
# Text Folio sends to Copilot (the labels of the conversation)
net-llm-acp-user = User
net-llm-acp-tool-result = Tool result
net-llm-acp-tag-instructions = instructions
net-llm-acp-tag-conversation = conversation
net-llm-acp-answer-as-quill = Answer as Quill, using only what these instructions ask for and without using tools.

# Folio engine (llama-server)
net-llm-engine-worker-missing = Quill's engine isn't installed: folio-llm-worker is missing next to Folio.
net-llm-engine-no-folder = Can't find Folio's folder.
net-llm-engine-not-responding = The Folio engine isn't responding.
net-llm-engine-bad-order = Invalid command for the engine.
net-llm-engine-other-model = Another model was requested while this one was loading.
net-llm-engine-stopped = The Folio engine stopped while loading the model.
net-llm-engine-garbled = The Folio engine replied with something that can't be understood.
net-llm-engine-chat-not-loaded = The chat model isn't loaded.
net-llm-engine-wrong-version = The Folio engine is a different version. Reinstall Folio.
net-llm-engine-rejected = The Folio engine rejected the request.
net-llm-engine-not-embedding = That model can't be used for search by meaning.
net-llm-engine-chunk-too-long = A passage is too long for the search model.
net-llm-engine-search-rejected = The search model rejected the request.
net-llm-engine-search-error = The search model returned an error.
net-llm-engine-search-garbled = The search model replied with something that can't be understood.
net-llm-engine-search-vectors = The search model returned vectors that don't fit.
net-llm-worker-server-missing = The Folio engine (llama-server) is missing. Reinstall Folio.
net-llm-worker-model-missing = Can't find the model file. Download it again.
net-llm-worker-out-of-memory = Not enough memory for this model. Try a lighter one or close other apps.
net-llm-worker-bad-model = The model file is corrupted or this engine doesn't support it. Download it again.
net-llm-worker-gpu = The graphics card reported an error while loading the model. Try updating its driver.
net-llm-worker-timeout = The model took too long to load.
net-llm-worker-spawn = Couldn't start the Folio engine.
net-llm-worker-other = The Folio engine closed while loading the model.

# Cloud providers and local servers
net-llm-provider-timeout = { $label } didn't respond in time.
net-llm-provider-cut = The connection to { $label } was cut before the answer finished.
net-llm-provider-garbled = { $label } returned a response that can't be understood.
net-llm-provider-no-tools = The model “{ $model }” from { $label } can't use tools.
net-llm-provider-bad-key = The key isn't valid or doesn't have permission.
net-llm-provider-no-credit = { $label } won't respond until the account has credit or payment set up.
net-llm-provider-rate-limit = The provider is limiting requests; try again in a moment.
net-llm-provider-context = The question and the sources don't fit in the model's context.
net-llm-provider-no-model = The model “{ $model }” isn't available on { $label }.
net-llm-provider-busy = { $label } is overloaded; try again in a moment.
net-llm-provider-server-error = { $label } returned an error (HTTP { $status }).
net-llm-provider-bad-request = { $label } rejected the request (HTTP { $status }).
net-llm-provider-cannot-connect = Couldn't connect to { $label }.
net-llm-provider-request-failed = Couldn't start the request.
net-llm-provider-request-ended = The request ended unexpectedly.
net-llm-provider-out-of-resources = { $label } ran out of resources and cut the answer short; try again in a moment.
net-llm-gemini-blocked = Gemini blocked the question.
net-llm-gemini-malformed = Gemini prepared a malformed tool call.
net-llm-gemini-refused = Gemini declined to answer this question.

# Model download and import
net-llm-dl-bad-size = The file isn't the size of { $name } ({ $len } bytes, expected { $expected }): it's incomplete or a different version.
net-llm-dl-bad-hash = The file doesn't match the SHA-256 fingerprint of { $name }: it isn't the official model or it's damaged. It wasn't copied.
net-llm-dl-no-space = Not enough space: { $need } MB needed, { $free } MB left.
net-llm-dl-cannot-read = Can't read the file: { $why }
net-llm-dl-cannot-create-dir = Can't create the models folder: { $why }
net-llm-dl-cannot-write-dir = Can't write to the models folder: { $why }
net-llm-dl-cannot-save = Couldn't save the model: { $why }
net-llm-dl-cannot-copy = Couldn't copy the model: { $why }
net-llm-dl-cannot-read-downloaded = Couldn't read the downloaded model: { $why }
net-llm-dl-bad-checksum = The downloaded file doesn't match its checksum; it was deleted.
net-llm-dl-offline = Can't reach the model server: { $why }
net-llm-dl-server-status = The model server responded { $status }
net-llm-dl-cut = The download was interrupted: { $why }
net-llm-dl-cut-at = The download was interrupted at { $at } of { $total } bytes

# Model catalog
net-llm-model-gemma-4-12b-it-q4-0 = Best with tools; graphics card with 10 GB free
net-llm-model-qwen3-5-4b-q4-k-m = Light and fast; graphics card with 6 GB free
net-llm-model-gpt-oss-20b-mxfp4 = Large; 16 GB cards and not recording meetings
net-llm-model-qwen3-5-0-8b-q8-0 = Minimal, for testing; can't take actions
net-llm-model-embeddinggemma-2-q8-0 = Search by meaning (recommended)
net-llm-model-qwen3-embedding-0-6b-q8-0 = Search by meaning (alternative)
net-llm-model-vision-label = Lets the model see images
net-llm-model-vision-name = { $model } vision

# Recommendations for this computer
net-llm-hw-gpu-word-unified = memory for graphics
net-llm-hw-gpu-word-dedicated = free graphics card memory
net-llm-hw-fits = { $mem } of { $what }: { $model } fits entirely.
net-llm-hw-ram-only = { $mem } of computer memory.
net-llm-hw-mem-of = { $mem } of { $what }.
net-llm-hw-no-gpu-unified = With { $mem } of memory there isn't enough left for graphics
net-llm-hw-no-gpu = No usable graphics card
net-llm-hw-only = Only { $mem } of { $what }
net-llm-hw-no-avx2 = { $why } and the processor has no AVX2: the model would be too slow.
net-llm-hw-background-only = { $why }: the processor can handle memory and the index, not chat. To chat, use Ollama, LM Studio or a key.
net-llm-hw-cannot = { $why }; using the processor takes 16 GB of memory ({ $have } available).
net-llm-hw-level-max = { $model } supports up to { $max }.
net-llm-hw-level-gpu = The graphics card doesn't have enough free memory for this level with { $model }.
net-llm-hw-level-pc = Your computer doesn't have enough free memory for this level with { $model }.

net-llm-engine-no-reply = The Folio engine did not respond.
