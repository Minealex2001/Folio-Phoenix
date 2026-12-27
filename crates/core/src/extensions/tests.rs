use super::*;

fn bt(id: &str, type_name: &str) -> BlockTypeDesc {
    BlockTypeDesc {
        id: id.into(),
        type_name: type_name.into(),
        aliases: Vec::new(),
        label: "Incidencia".into(),
        description: String::new(),
        keywords: Vec::new(),
        caps: BlockCaps { creatable: true, ..BlockCaps::OPAQUE },
        fallback: Fallback::Placeholder,
    }
}

fn cmd(id: &str, target: CommandTarget) -> CommandDesc {
    CommandDesc { id: id.into(), label: "Incidencia de GitHub".into(), hint: String::new(), keywords: vec!["github".into()], category: CommandCategory::Advanced, target }
}

/// A small, valid extension: one block type, the command that makes it, an importer and an exporter.
fn github() -> Contributions {
    Contributions {
        block_types: vec![bt("com.ejemplo.github.issue-block", "com.ejemplo.github.issue")],
        commands: vec![cmd("com.ejemplo.github.issues", CommandTarget::InsertBlock { type_name: "com.ejemplo.github.issue".into() })],
        importers: vec![ImporterDesc {
            id: "com.ejemplo.github.import".into(),
            label: "GitHub".into(),
            description: String::new(),
            extensions: vec!["ghjson".into()],
            media_types: vec!["application/json".into()],
            folders: false,
        }],
        exporters: vec![ExporterDesc {
            id: "com.ejemplo.github.export".into(),
            label: "GitHub".into(),
            description: String::new(),
            extension: "ghjson".into(),
            media_type: "application/json".into(),
        }],
        ..Contributions::new()
    }
}

#[test]
fn builtins_go_through_the_same_checks() {
    let r = Registry::with_builtins();
    assert!(r.extensions().is_empty());
    assert_eq!(r.command("folio.command.h1").map(|c| c.label.as_str()), Some("Título 1"));
    assert_eq!(r.block_type("kanban").map(|b| b.label.as_str()), Some("Tablero Kanban"));
    // Older spellings resolve to the same type.
    assert_eq!(r.block_type("heading1").map(|b| b.type_name.as_str()), Some("h1"));
    assert_eq!(r.origin_of("folio.block.kanban"), Some(&Origin::Builtin));
    // Every command that makes a block names a registered, creatable type.
    for c in r.commands() {
        if let Some(t) = c.block_type() {
            assert!(r.block_type(t).is_some_and(|b| b.caps.creatable), "{}", c.id);
        }
    }
    assert_eq!(r.exporters().map(|e| e.label.as_str()).collect::<Vec<_>>(), ["Markdown", "HTML", "PDF", "Texto"]);
    assert_eq!(r.importer_for_file("Copia.FOLIOBACKUP").map(|i| i.id.as_str()), Some(ids::IMPORT_BACKUP));
    assert_eq!(r.importer_for_file("nota.md").map(|i| i.id.as_str()), Some(ids::IMPORT_MARKDOWN));
    assert!(r.importer_for_file("sin-extension").is_none());
    // The shared instance is the same catalogue.
    assert_eq!(builtin().commands().count(), r.commands().count());
}

#[test]
fn an_extension_registers_and_unregisters_only_its_own() {
    let mut r = Registry::with_builtins();
    let before = (r.block_types().count(), r.commands().count(), r.importers().count(), r.exporters().count());
    r.register("com.ejemplo.github", github()).unwrap();
    assert_eq!(r.extensions(), ["com.ejemplo.github"]);
    assert_eq!(r.block_label("com.ejemplo.github.issue"), "Incidencia");
    assert_eq!(r.command("com.ejemplo.github.issues").and_then(|c| c.block_type()), Some("com.ejemplo.github.issue"));
    assert_eq!(r.origin_of("com.ejemplo.github.issues"), Some(&Origin::Extension("com.ejemplo.github".into())));
    assert_eq!(r.importer_for_file("x.ghjson").map(|i| i.id.as_str()), Some("com.ejemplo.github.import"));
    // Its commands come after Folio's own.
    assert_eq!(r.commands().last().map(|c| c.id.as_str()), Some("com.ejemplo.github.issues"));

    assert_eq!(r.unregister("com.ejemplo.github"), Ok(4));
    assert_eq!(before, (r.block_types().count(), r.commands().count(), r.importers().count(), r.exporters().count()));
    assert!(r.extensions().is_empty());
    // Once gone, its stored type falls back to its own name.
    assert_eq!(r.block_label("com.ejemplo.github.issue"), "com.ejemplo.github.issue");
    assert_eq!(r.unregister("com.ejemplo.github"), Err(RegistryError::NotRegistered("com.ejemplo.github".into())));
}

#[test]
fn two_extensions_are_independent() {
    let mut r = Registry::with_builtins();
    r.register("com.ejemplo.github", github()).unwrap();
    let mut other = Contributions::new();
    other.commands.push(cmd("org.otra.fecha", CommandTarget::Inline));
    r.register("org.otra", other).unwrap();
    r.unregister("com.ejemplo.github").unwrap();
    assert!(r.command("org.otra.fecha").is_some());
    assert!(r.command("com.ejemplo.github.issues").is_none());
}

#[test]
fn folio_itself_cannot_be_unregistered_or_impersonated() {
    let mut r = Registry::with_builtins();
    assert_eq!(r.unregister(BUILTIN), Err(RegistryError::Builtin));
    assert!(r.command("folio.command.h1").is_some());
    for id in ["folio", "folio.extra"] {
        assert_eq!(r.register(id, Contributions::new()), Err(RegistryError::ExtensionTaken(id.into())));
    }
    // One part only is not a namespace an extension may take.
    assert_eq!(r.register("github", Contributions::new()), Err(RegistryError::ExtensionTaken("github".into())));
    r.register("com.ejemplo.github", github()).unwrap();
    assert_eq!(r.register("com.ejemplo.github", Contributions::new()), Err(RegistryError::ExtensionTaken("com.ejemplo.github".into())));
}

/// Registering `c` fails with `err` and leaves the registry exactly as it was.
fn refused(c: Contributions, err: RegistryError) {
    let mut r = Registry::with_builtins();
    let snapshot = format!("{r:?}");
    assert_eq!(r.register("com.ejemplo.github", c), Err(err));
    assert_eq!(format!("{r:?}"), snapshot, "a refused batch left something behind");
}

#[test]
fn a_bad_batch_registers_nothing() {
    // A foreign id after valid ones: the valid ones are not kept either.
    let mut c = github();
    c.exporters[0].id = "folio.export.github".into();
    refused(c, RegistryError::ForeignNamespace { extension: "com.ejemplo.github".into(), id: "folio.export.github".into() });

    // A prefix of the namespace is not inside it.
    let mut c = github();
    c.importers[0].id = "com.ejemplo.githubx.import".into();
    refused(c, RegistryError::ForeignNamespace { extension: "com.ejemplo.github".into(), id: "com.ejemplo.githubx.import".into() });

    // Duplicate id inside the batch, across kinds.
    let mut c = github();
    c.exporters[0].id = "com.ejemplo.github.import".into();
    refused(c, RegistryError::DuplicateId("com.ejemplo.github.import".into()));

    // Invalid characters.
    let mut c = github();
    c.commands[0].id = "com.ejemplo.github.Issues".into();
    refused(c, RegistryError::BadId("com.ejemplo.github.Issues".into()));

    // A block type that takes a built-in name, or one outside the namespace.
    let mut c = github();
    c.block_types[0].type_name = "kanban".into();
    c.commands.clear();
    refused(c, RegistryError::ForeignNamespace { extension: "com.ejemplo.github".into(), id: "kanban".into() });
    let mut c = github();
    c.block_types[0].aliases = vec!["paragraph".into()];
    refused(c, RegistryError::ForeignNamespace { extension: "com.ejemplo.github".into(), id: "paragraph".into() });

    // The same type name twice.
    let mut c = github();
    let mut second = bt("com.ejemplo.github.issue-2", "com.ejemplo.github.issue");
    second.label = "Otra".into();
    c.block_types.push(second);
    refused(c, RegistryError::DuplicateTypeName("com.ejemplo.github.issue".into()));

    // A command that makes a type nobody registered, or one that is not creatable.
    let mut c = github();
    c.commands[0].target = CommandTarget::InsertBlock { type_name: "com.ejemplo.github.pr".into() };
    refused(c, RegistryError::UnknownBlockType { command: "com.ejemplo.github.issues".into(), type_name: "com.ejemplo.github.pr".into() });
    let mut c = github();
    c.block_types[0].caps.creatable = false;
    refused(c, RegistryError::NotCreatable { command: "com.ejemplo.github.issues".into(), type_name: "com.ejemplo.github.issue".into() });

    // Another version of the contract.
    let mut c = github();
    c.api_version = API_VERSION + 1;
    refused(c, RegistryError::ApiVersion { wanted: API_VERSION + 1, have: API_VERSION });
}

#[test]
fn an_extension_cannot_reuse_another_extensions_ids_or_types() {
    let mut r = Registry::with_builtins();
    r.register("com.ejemplo.github", github()).unwrap();
    // A different extension may not register a type under the first one's namespace.
    let mut c = Contributions::new();
    c.block_types.push(bt("com.ejemplo.gitlab.issue-block", "com.ejemplo.github.issue"));
    assert_eq!(
        r.register("com.ejemplo.gitlab", c),
        Err(RegistryError::ForeignNamespace { extension: "com.ejemplo.gitlab".into(), id: "com.ejemplo.github.issue".into() })
    );
    assert_eq!(r.extensions(), ["com.ejemplo.github"]);
    // A command may make a type another extension registered (it is looked up, not owned).
    let mut c = Contributions::new();
    c.commands.push(cmd("com.ejemplo.gitlab.issue", CommandTarget::InsertBlock { type_name: "com.ejemplo.github.issue".into() }));
    r.register("com.ejemplo.gitlab", c).unwrap();
}

#[test]
fn ids() {
    assert!(valid_id("folio.command.insert-date"));
    assert!(valid_id("com.ejemplo.github.issues"));
    assert!(valid_id("a1.b_2"));
    for bad in ["", ".a", "a.", "a..b", "A.b", "a.-b", "a b", "a/b", "ñ.b"] {
        assert!(!valid_id(bad), "{bad:?}");
    }
}

#[test]
fn an_unregistered_block_round_trips_untouched() {
    let line = r#"{"checked":true,"depth":2,"id":"b1","issue":{"number":7,"repo":"x/y"},"text":"{\"raw\":1}","type":"com.ejemplo.github.issue","v":3}"#;
    let block: crate::Block = serde_json::from_str(line).unwrap();
    assert!(builtin().block_type(&block.kind).is_none());
    assert_eq!(builtin().block_label(&block.kind), "com.ejemplo.github.issue");
    assert_eq!(block.text, r#"{"raw":1}"#);
    assert!(block.extra.contains_key("issue"));
    assert_eq!(crate::block_to_canonical_json(&block), line);
}

#[test]
fn the_catalogue_speaks_each_language_and_searches_in_both() {
    let en = Registry::with_builtins_in(folio_i18n::Lang::En);
    let es = Registry::with_builtins_in(folio_i18n::Lang::Es);
    assert_eq!(en.command("folio.command.h1").map(|c| c.label.as_str()), Some("Heading 1"));
    assert_eq!(es.command("folio.command.h1").map(|c| c.label.as_str()), Some("Título 1"));
    assert_eq!(en.block_type("kanban").map(|b| b.label.as_str()), Some("Kanban board"));
    assert_eq!(en.exporters().map(|e| e.label.as_str()).collect::<Vec<_>>(), ["Markdown", "HTML", "PDF", "Text"]);
    // The same commands, in the same order, whatever the language.
    assert_eq!(en.commands().map(|c| c.id.as_str()).collect::<Vec<_>>(), es.commands().map(|c| c.id.as_str()).collect::<Vec<_>>());
    // Typing the other language's word still finds the command.
    let kw = |r: &Registry| r.command("folio.command.bullet").unwrap().keywords.clone();
    assert!(kw(&en).iter().any(|w| w == "viñetas" || w == "vinetas") && kw(&en).iter().any(|w| w == "bulleted"));
    assert!(kw(&es).iter().any(|w| w == "bulleted"));
    // Every message the catalogue needs exists in both languages.
    for r in [&en, &es] {
        for b in r.block_types() {
            assert!(!b.label.starts_with("shell-ext-") && !b.description.starts_with("shell-ext-"), "{}", b.id);
        }
        for c in r.commands() {
            assert!(!c.label.starts_with("shell-ext-") && !c.hint.starts_with("shell-ext-"), "{}", c.id);
        }
    }
}
