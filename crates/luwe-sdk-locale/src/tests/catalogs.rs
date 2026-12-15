use std::collections::{BTreeMap, HashSet};

use crate::catalog::{load_with_root, Argument, Diagnostic};
use crate::context::create_with_root;
use crate::error::ErrorCode;
use crate::Decimal;
use crate::Instant;

fn catalog(language: &str, messages: &[String]) -> String {
    let mut text = format!("luwe-sdk-catalog 1\nsyntax MF2 2.0\nlanguage {language}\n");
    for message in messages {
        text.push('\n');
        text.push_str(message);
    }
    text
}

fn simple(id: &str, text: &str) -> String {
    format!("message {id}\npattern {text}\n")
}

fn plural(id: &str, param: &str, branches: &[(&str, &str)]) -> String {
    let mut message = format!("message {id}\nparam {param} Int64\npattern+\n");
    message.push_str(&format!(".match {{${param} :number select=plural}}\n"));
    for (key, text) in branches {
        message.push_str(key);
        message.push_str(" {{");
        message.push_str(text);
        message.push_str("}}\n");
    }
    message.push_str("end\n");
    message
}

fn plural_decimal(id: &str, param: &str, branches: &[(&str, &str)]) -> String {
    let mut message = format!("message {id}\nparam {param} Decimal\npattern+\n");
    message.push_str(&format!(".match {{${param} :number}}\n"));
    for (key, text) in branches {
        message.push_str(key);
        message.push_str(" {{");
        message.push_str(text);
        message.push_str("}}\n");
    }
    message.push_str("end\n");
    message
}

fn bundle_map(entries: &[(&str, String)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|(language, content)| (language.to_string(), content.clone()))
        .collect()
}

fn context_for(language: &str) -> crate::LocaleContext {
    create_with_root(
        &super::data_root(),
        &[language],
        "CN",
        "Asia/Shanghai",
        "h23",
        "48.2.3",
        "2024a",
    )
    .unwrap()
}

fn diagnostic_set(diagnostics: &[Diagnostic]) -> HashSet<(String, Option<String>, ErrorCode)> {
    diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.language.clone(),
                diagnostic.message_id.clone(),
                diagnostic.code,
            )
        })
        .collect()
}

#[test]
fn resolves_catalog_fallback_per_message() {
    let root = super::data_root();
    let source = catalog(
        "en",
        &[
            simple("exact-hit", "en exact"),
            simple("fallback-parent", "en parent"),
            simple("fallback-next", "en next"),
            simple("fallback-source", "en source"),
        ],
    );
    let zh_cn = catalog("zh-Hans-CN", &[simple("exact-hit", "zh-cn exact")]);
    let zh_hans = catalog("zh-Hans", &[simple("fallback-parent", "zh-hans parent")]);
    let fr = catalog("fr", &[simple("fallback-next", "fr next")]);
    let de = catalog("de", &[simple("fallback-source", "de source")]);
    let catalogs = bundle_map(&[
        ("en", source),
        ("zh-Hans-CN", zh_cn),
        ("zh-Hans", zh_hans),
        ("fr", fr),
        ("de", de),
    ]);
    let result = load_with_root(&root, "en", &catalogs, "48.2.3").unwrap();
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let bundle = result.bundle.unwrap();
    let ctx = create_with_root(
        &root,
        &["zh-Hans-CN", "fr"],
        "CN",
        "Asia/Shanghai",
        "h23",
        "48.2.3",
        "2024a",
    )
    .unwrap();
    assert_eq!(ctx.resolved_languages(), ["zh-Hans-CN", "zh-Hans", "fr"]);

    let exact = bundle.translate(&ctx, "exact-hit", &[]).unwrap();
    assert_eq!(exact.text, "zh-cn exact");
    assert_eq!(exact.requested_language, "zh-Hans-CN");
    assert_eq!(exact.resolved_language, "zh-Hans-CN");

    let parent = bundle.translate(&ctx, "fallback-parent", &[]).unwrap();
    assert_eq!(parent.text, "zh-hans parent");
    assert_eq!(parent.requested_language, "zh-Hans-CN");
    assert_eq!(parent.resolved_language, "zh-Hans");

    let next = bundle.translate(&ctx, "fallback-next", &[]).unwrap();
    assert_eq!(next.text, "fr next");
    assert_eq!(next.resolved_language, "fr");

    let source_hit = bundle.translate(&ctx, "fallback-source", &[]).unwrap();
    assert_eq!(source_hit.text, "en source");
    assert_eq!(source_hit.resolved_language, "en");

    let missing = bundle
        .translate(&ctx, "missing-everywhere", &[])
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::MissingMessage);

    let v2_context = create_with_root(
        &root,
        &["zh-Hans-CN", "fr"],
        "CN",
        "Asia/Shanghai",
        "h23",
        "49.0.0",
        "2024a",
    )
    .unwrap();
    let mismatch = bundle
        .translate(&v2_context, "fallback-source", &[])
        .unwrap_err();
    assert_eq!(mismatch.code, ErrorCode::InvalidContext);

    let unavailable = load_with_root(&root, "en", &catalogs, "V_uninstalled").unwrap_err();
    assert_eq!(unavailable.code, ErrorCode::DataVersionUnavailable);
}

#[test]
fn rejects_malformed_catalogs_at_load() {
    let root = super::data_root();
    let good_source = catalog("en", &[simple("hello", "Hello")]);

    for bad_source in [
        "luwe-sdk-catalog 1\nsyntax MF1\nlanguage en\n\nmessage hello\npattern Hello\n".to_string(),
        "luwe-sdk-catalog 1\nlanguage en\n\nmessage hello\npattern Hello\n".to_string(),
        "luwe-sdk-catalog 1\nsyntax MF2 2.1\nlanguage en\n\nmessage hello\npattern Hello\n"
            .to_string(),
        "not a catalog".to_string(),
    ] {
        let catalogs = bundle_map(&[("en", bad_source)]);
        let error = load_with_root(&root, "en", &catalogs, "48.2.3").unwrap_err();
        assert_eq!(error.code, ErrorCode::CatalogInvalid);
    }

    let mf1_translation =
        "luwe-sdk-catalog 1\nsyntax MF1\nlanguage fr\n\nmessage hello\npattern Bonjour\n"
            .to_string();
    let catalogs = bundle_map(&[("en", good_source.clone()), ("fr", mf1_translation)]);
    let result = load_with_root(&root, "en", &catalogs, "48.2.3").unwrap();
    let diagnostics = diagnostic_set(&result.diagnostics);
    assert!(diagnostics.contains(&("fr".into(), None, ErrorCode::CatalogInvalid)));
    assert_eq!(result.diagnostics.len(), 1);
    let bundle = result.bundle.unwrap();
    let fr_ctx = context_for("fr");
    let translated = bundle.translate(&fr_ctx, "hello", &[]).unwrap();
    assert_eq!(translated.text, "Hello");
    assert_eq!(translated.resolved_language, "en");

    let duplicate_source = catalog("en", &[simple("dup", "One"), simple("dup", "Two")]);
    let catalogs = bundle_map(&[("en", duplicate_source)]);
    let error = load_with_root(&root, "en", &catalogs, "48.2.3").unwrap_err();
    assert_eq!(error.code, ErrorCode::DuplicateMessageId);

    let duplicate_translation =
        catalog("fr", &[simple("dup", "Premier"), simple("dup", "Deuxieme")]);
    let source = catalog("en", &[simple("dup", "Source"), simple("other", "Other")]);
    let catalogs = bundle_map(&[("en", source), ("fr", duplicate_translation)]);
    let result = load_with_root(&root, "en", &catalogs, "48.2.3").unwrap();
    let diagnostics = diagnostic_set(&result.diagnostics);
    assert_eq!(
        diagnostics,
        HashSet::from([(
            "fr".into(),
            Some("dup".into()),
            ErrorCode::DuplicateMessageId
        )])
    );
    let bundle = result.bundle.unwrap();
    let translated = bundle.translate(&fr_ctx, "dup", &[]).unwrap();
    assert_eq!(translated.text, "Source");
    assert_eq!(translated.resolved_language, "en");

    let mismatched_language = catalog("fr", &[simple("hello", "Bonjour")]);
    let catalogs = bundle_map(&[("de", mismatched_language)]);
    let catalogs_with_source = {
        let mut map = catalogs;
        map.insert("en".into(), good_source.clone());
        map
    };
    let result = load_with_root(&root, "en", &catalogs_with_source, "48.2.3").unwrap();
    assert!(diagnostic_set(&result.diagnostics).contains(&(
        "de".into(),
        None,
        ErrorCode::CatalogInvalid
    )));

    let unsupported_translation = catalog("zz", &[simple("hello", "Hello")]);
    let catalogs = bundle_map(&[("en", good_source.clone()), ("zz", unsupported_translation)]);
    let result = load_with_root(&root, "en", &catalogs, "48.2.3").unwrap();
    assert!(diagnostic_set(&result.diagnostics).contains(&(
        "zz".into(),
        None,
        ErrorCode::CatalogInvalid
    )));

    let non_canonical = bundle_map(&[("EN", catalog("en", &[simple("hello", "Hello")]))]);
    let error = load_with_root(&root, "en", &non_canonical, "48.2.3").unwrap_err();
    assert_eq!(error.code, ErrorCode::CatalogInvalid);

    let unknown_id = catalog(
        "fr",
        &[simple("hello", "Bonjour"), simple("extra", "Extra")],
    );
    let catalogs = bundle_map(&[("en", good_source), ("fr", unknown_id)]);
    let result = load_with_root(&root, "en", &catalogs, "48.2.3").unwrap();
    assert!(diagnostic_set(&result.diagnostics).contains(&(
        "fr".into(),
        Some("extra".into()),
        ErrorCode::CatalogInvalid
    )));
}

#[test]
fn validates_plural_branch_sets() {
    let root = super::data_root();
    let valid_en = |id: &str| {
        plural(
            id,
            "count",
            &[
                ("one", "one item"),
                ("other", "other item"),
                ("*", "other item"),
            ],
        )
    };
    let source = catalog(
        "en",
        &[
            plural(
                "fr-valid",
                "count",
                &[("one", "en one"), ("other", "en other"), ("*", "en other")],
            ),
            valid_en("pl-miss-req"),
            valid_en("pl-miss-other"),
            valid_en("pl-extra-branch"),
            valid_en("pl-missing-fallback"),
            valid_en("pl-missing-fallback-and-cat"),
            plural(
                "pl-source-broken",
                "count",
                &[("other", "en other"), ("*", "en other")],
            ),
            plural(
                "pl-source-missing-fallback",
                "count",
                &[("one", "en one"), ("other", "en other")],
            ),
            plural(
                "fr-duplicate",
                "count",
                &[("one", "en one"), ("other", "en other"), ("*", "en other")],
            ),
        ],
    );
    let fr = catalog(
        "fr",
        &[
            plural(
                "fr-valid",
                "count",
                &[
                    ("one", "fr one"),
                    ("many", "fr many"),
                    ("other", "fr other"),
                    ("*", "fr other"),
                ],
            ),
            plural(
                "pl-miss-req",
                "count",
                &[("one", "fr un"), ("other", "fr autre"), ("*", "fr autre")],
            ),
            plural(
                "pl-miss-other",
                "count",
                &[
                    ("one", "fr un"),
                    ("many", "fr beaucoup"),
                    ("*", "fr beaucoup"),
                ],
            ),
            plural(
                "pl-extra-branch",
                "count",
                &[
                    ("one", "fr un"),
                    ("many", "fr beaucoup"),
                    ("other", "fr autre"),
                    ("few", "fr peu"),
                    ("*", "fr autre"),
                ],
            ),
            plural(
                "pl-missing-fallback",
                "count",
                &[
                    ("one", "fr un"),
                    ("many", "fr beaucoup"),
                    ("other", "fr autre"),
                ],
            ),
            plural(
                "pl-missing-fallback-and-cat",
                "count",
                &[("one", "fr un"), ("other", "fr autre")],
            ),
            plural(
                "fr-duplicate",
                "count",
                &[
                    ("one", "fr un"),
                    ("many", "fr beaucoup"),
                    ("other", "fr autre"),
                    ("*", "fr autre"),
                ],
            ),
        ],
    );
    let catalogs = bundle_map(&[("en", source), ("fr", fr)]);
    let result = load_with_root(&root, "en", &catalogs, "48.2.3").unwrap();
    let diagnostics = diagnostic_set(&result.diagnostics);
    let expected: HashSet<(String, Option<String>, ErrorCode)> = HashSet::from([
        (
            "fr".into(),
            Some("pl-miss-req".into()),
            ErrorCode::PluralBranchMissing,
        ),
        (
            "fr".into(),
            Some("pl-miss-other".into()),
            ErrorCode::PluralBranchMissing,
        ),
        (
            "fr".into(),
            Some("pl-extra-branch".into()),
            ErrorCode::PluralBranchMissing,
        ),
        (
            "fr".into(),
            Some("pl-missing-fallback".into()),
            ErrorCode::CatalogInvalid,
        ),
        (
            "fr".into(),
            Some("pl-missing-fallback-and-cat".into()),
            ErrorCode::CatalogInvalid,
        ),
        (
            "en".into(),
            Some("pl-source-broken".into()),
            ErrorCode::PluralBranchMissing,
        ),
        (
            "en".into(),
            Some("pl-source-missing-fallback".into()),
            ErrorCode::CatalogInvalid,
        ),
    ]);
    assert_eq!(diagnostics, expected);
    assert_eq!(result.diagnostics.len(), expected.len());
    let bundle = result.bundle.unwrap();

    let en_ctx = context_for("en");
    let fr_ctx = context_for("fr");
    assert_eq!(
        bundle
            .translate(&en_ctx, "fr-valid", &[("count", Argument::Int64(1))])
            .unwrap()
            .text,
        "en one"
    );
    assert_eq!(
        bundle
            .translate(&fr_ctx, "fr-valid", &[("count", Argument::Int64(1))])
            .unwrap()
            .text,
        "fr one"
    );
    assert_eq!(
        bundle
            .translate(&fr_ctx, "fr-valid", &[("count", Argument::Int64(2))])
            .unwrap()
            .text,
        "fr other"
    );
    assert_eq!(
        bundle
            .translate(
                &fr_ctx,
                "fr-valid",
                &[("count", Argument::Int64(1_000_000))]
            )
            .unwrap()
            .text,
        "fr many"
    );

    for invalid_id in [
        "pl-miss-req",
        "pl-miss-other",
        "pl-extra-branch",
        "pl-missing-fallback",
        "pl-missing-fallback-and-cat",
    ] {
        let translated = bundle
            .translate(&fr_ctx, invalid_id, &[("count", Argument::Int64(2))])
            .unwrap();
        assert_eq!(translated.requested_language, "fr");
        assert_eq!(translated.resolved_language, "en");
        assert_eq!(translated.text, "other item");
    }
    for broken_source in ["pl-source-broken", "pl-source-missing-fallback"] {
        let error = bundle
            .translate(&en_ctx, broken_source, &[("count", Argument::Int64(1))])
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::MissingMessage);
    }

    // Duplicate translation ID disables only that language's message.
    let source_dup = catalog(
        "en",
        &[simple("dup-id", "source"), simple("kept", "kept source")],
    );
    let fr_dup = catalog(
        "fr",
        &[
            simple("dup-id", "fr one"),
            simple("dup-id", "fr two"),
            simple("kept", "fr kept"),
        ],
    );
    let catalogs = bundle_map(&[("en", source_dup), ("fr", fr_dup)]);
    let result = load_with_root(&root, "en", &catalogs, "48.2.3").unwrap();
    assert!(diagnostic_set(&result.diagnostics).contains(&(
        "fr".into(),
        Some("dup-id".into()),
        ErrorCode::DuplicateMessageId
    )));
    let bundle = result.bundle.unwrap();
    assert_eq!(
        bundle
            .translate(&fr_ctx, "dup-id", &[])
            .unwrap()
            .resolved_language,
        "en"
    );
    assert_eq!(
        bundle.translate(&fr_ctx, "kept", &[]).unwrap().text,
        "fr kept"
    );
}

#[test]
fn validates_mf2_subset_and_schema_at_load() {
    let root = super::data_root();
    let fr_ctx = context_for("fr");

    let bad_source = catalog(
        "en",
        &[
            "message bad-at\nparam at Instant\npattern Hello {$at :datetime dateStyle=full}\n"
                .to_string(),
            "message int-text\nparam count Int64\npattern Count {$count}\n".to_string(),
            "message unterminated\nparam name Text\npattern Hello {$name\n".to_string(),
            "message unknown-param\nparam name Text\npattern Hello {$missing}\n".to_string(),
        ],
    );
    let catalogs = bundle_map(&[("en", bad_source)]);
    let result = load_with_root(&root, "en", &catalogs, "48.2.3").unwrap();
    let diagnostics = diagnostic_set(&result.diagnostics);
    for id in ["bad-at", "int-text", "unterminated", "unknown-param"] {
        assert!(
            diagnostics.contains(&("en".into(), Some(id.into()), ErrorCode::CatalogInvalid)),
            "missing diagnostic for {id}: {diagnostics:?}"
        );
    }
    let bundle = result.bundle.unwrap();
    let en_ctx = context_for("en");
    let bad_instant = Instant::parse("2026-06-01T00:30:00Z").unwrap();
    for id in ["bad-at", "int-text", "unterminated", "unknown-param"] {
        let args: Vec<(&str, Argument<'_>)> = if id == "bad-at" {
            vec![("at", Argument::Instant(&bad_instant))]
        } else if id == "int-text" {
            vec![("count", Argument::Int64(1))]
        } else {
            vec![("name", Argument::Text("x"))]
        };
        let error = bundle.translate(&en_ctx, id, &args).unwrap_err();
        assert_eq!(error.code, ErrorCode::MissingMessage);
    }

    let source = catalog(
        "en",
        &[
            "message greet\nparam name Text\npattern Hello {$name}".to_string(),
            "message good-at\nparam at Instant\npattern At {$at}".to_string(),
            plural("items", "count", &[("one", "one"), ("other", "other"), ("*", "other")]),
            "message duplicate-key\nparam count Int64\npattern+\n.match {$count :number select=plural}\none {{a}}\none {{b}}\nother {{c}}\n* {{c}}\nend\n".to_string(),
        ],
    );
    let fr = catalog(
        "fr",
        &[
            "message greet\nparam name Text\npattern Bonjour {$name :string}".to_string(),
            "message good-at\nparam at Instant\npattern A {$at :datetime dateStyle=full}".to_string(),
            "message items\nparam count Int64\nparam extra Text\npattern+\n.match {$count :number select=ordinal}\none {{un}}\n* {{autre}}\nend\n".to_string(),
        ],
    );
    let catalogs = bundle_map(&[("en", source), ("fr", fr)]);
    let result = load_with_root(&root, "en", &catalogs, "48.2.3").unwrap();
    let diagnostics = diagnostic_set(&result.diagnostics);
    assert!(diagnostics.contains(&("fr".into(), Some("greet".into()), ErrorCode::CatalogInvalid)));
    assert!(diagnostics.contains(&(
        "fr".into(),
        Some("good-at".into()),
        ErrorCode::CatalogInvalid
    )));
    // schema mismatch (extra Text param) takes precedence over the ordinal selector error
    assert!(diagnostics.contains(&("fr".into(), Some("items".into()), ErrorCode::CatalogInvalid)));
    assert!(!diagnostics.contains(&(
        "fr".into(),
        Some("items".into()),
        ErrorCode::PluralBranchMissing
    )));
    assert!(diagnostics.contains(&(
        "en".into(),
        Some("duplicate-key".into()),
        ErrorCode::CatalogInvalid
    )));
    let bundle = result.bundle.unwrap();
    let instant = Instant::parse("2026-06-01T00:30:00Z").unwrap();
    let greet = bundle
        .translate(&fr_ctx, "greet", &[("name", Argument::Text("Ada"))])
        .unwrap();
    assert_eq!(greet.text, "Hello Ada");
    assert_eq!(greet.resolved_language, "en");
    let good_at = bundle
        .translate(&fr_ctx, "good-at", &[("at", Argument::Instant(&instant))])
        .unwrap();
    assert_eq!(good_at.resolved_language, "en");
    assert!(
        good_at.text.starts_with("At 1 juin 2026, 08:30"),
        "{}",
        good_at.text
    );
    let items = bundle
        .translate(&fr_ctx, "items", &[("count", Argument::Int64(1))])
        .unwrap();
    assert_eq!(items.resolved_language, "en");
    assert_eq!(items.text, "one");

    // Ordinal/exact selector without schema mismatch must be CatalogInvalid only.
    let source = catalog(
        "en",
        &[plural(
            "ord",
            "count",
            &[("one", "one"), ("other", "other"), ("*", "other")],
        )],
    );
    for selector in ["select=ordinal", "select=exact"] {
        let fr = catalog(
            "fr",
            &[format!(
                "message ord\nparam count Int64\npattern+\n.match {{$count :number {selector}}}\none {{{{un}}}}\n* {{{{autre}}}}\nend\n"
            )],
        );
        let catalogs = bundle_map(&[("en", source.clone()), ("fr", fr)]);
        let result = load_with_root(&root, "en", &catalogs, "48.2.3").unwrap();
        let diagnostics = diagnostic_set(&result.diagnostics);
        assert!(
            diagnostics.contains(&("fr".into(), Some("ord".into()), ErrorCode::CatalogInvalid)),
            "{selector}: {diagnostics:?}"
        );
        assert!(!diagnostics.contains(&(
            "fr".into(),
            Some("ord".into()),
            ErrorCode::PluralBranchMissing
        )));
    }
}

#[test]
fn renders_typed_arguments_and_rejects_invalid_arguments() {
    let root = super::data_root();
    let source = catalog(
        "en",
        &[
            "message text\nparam name Text\npattern Hello {$name}\n".to_string(),
            "message bools\nparam flag Boolean\nparam at Instant\npattern {$flag}|{$at}\n"
                .to_string(),
            plural(
                "items",
                "count",
                &[
                    ("one", "one {$label}"),
                    ("other", "many {$label}"),
                    ("*", "many {$label}"),
                ],
            )
            .replace(
                "message items\nparam count Int64",
                "message items\nparam count Int64\nparam label Text",
            ),
            plural_decimal(
                "decimals",
                "count",
                &[("one", "one"), ("other", "other"), ("*", "other")],
            ),
        ],
    );
    let catalogs = bundle_map(&[("en", source)]);
    let result = load_with_root(&root, "en", &catalogs, "48.2.3").unwrap();
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let bundle = result.bundle.unwrap();

    let ctx = create_with_root(
        &root,
        &["en"],
        "CN",
        "Asia/Shanghai",
        "h23",
        "48.2.3",
        "2024a",
    )
    .unwrap();
    assert_eq!(
        bundle
            .translate(&ctx, "text", &[("name", Argument::Text("world"))])
            .unwrap()
            .text,
        "Hello world"
    );
    assert_eq!(
        bundle
            .translate(&ctx, "text", &[("name", Argument::Text("{$flag}"))])
            .unwrap()
            .text,
        "Hello {$flag}"
    );
    let instant = Instant::parse("2026-06-01T00:30:00Z").unwrap();
    assert_eq!(
        bundle
            .translate(
                &ctx,
                "bools",
                &[
                    ("flag", Argument::Boolean(true)),
                    ("at", Argument::Instant(&instant))
                ]
            )
            .unwrap()
            .text,
        "true|Jun 1, 2026, 08:30"
    );
    assert_eq!(
        bundle
            .translate(
                &ctx,
                "bools",
                &[
                    ("flag", Argument::Boolean(false)),
                    ("at", Argument::Instant(&instant))
                ]
            )
            .unwrap()
            .text,
        "false|Jun 1, 2026, 08:30"
    );
    assert_eq!(
        bundle
            .translate(
                &ctx,
                "items",
                &[
                    ("count", Argument::Int64(1)),
                    ("label", Argument::Text("thing"))
                ]
            )
            .unwrap()
            .text,
        "one thing"
    );
    assert_eq!(
        bundle
            .translate(
                &ctx,
                "items",
                &[
                    ("count", Argument::Int64(i64::MIN)),
                    ("label", Argument::Text("thing"))
                ]
            )
            .unwrap()
            .text,
        "many thing"
    );
    assert_eq!(
        bundle
            .translate(
                &ctx,
                "items",
                &[
                    ("count", Argument::Int64(i64::MAX)),
                    ("label", Argument::Text("thing"))
                ]
            )
            .unwrap()
            .text,
        "many thing"
    );

    let decimal_34 = Decimal::parse("1234567890123456789012345678901234").unwrap();
    assert_eq!(decimal_34.to_string(), "1234567890123456789012345678901234");
    assert_eq!(
        bundle
            .translate(
                &ctx,
                "decimals",
                &[("count", Argument::Decimal(&decimal_34))]
            )
            .unwrap()
            .text,
        "other"
    );
    assert_eq!(
        Decimal::parse("12345678901234567890123456789012345")
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        Decimal::parse("NaN").unwrap_err().code,
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        Decimal::parse("1e6145").unwrap_err().code,
        ErrorCode::InvalidArgument
    );

    let cases: Vec<(&str, Vec<(&str, Argument<'_>)>)> = vec![
        ("text", vec![]),
        (
            "text",
            vec![
                ("name", Argument::Text("a")),
                ("extra", Argument::Text("b")),
            ],
        ),
        ("text", vec![("name", Argument::Int64(1))]),
        ("items", vec![("count", Argument::Int64(1))]),
        (
            "items",
            vec![
                ("count", Argument::Text("secret-value")),
                ("label", Argument::Text("x")),
            ],
        ),
        (
            "items",
            vec![
                ("count", Argument::Int64(i64::MAX)),
                ("count", Argument::Int64(i64::MIN)),
            ],
        ),
    ];
    for (message, arguments) in cases {
        let error = bundle.translate(&ctx, message, &arguments).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert!(!error.diagnostic.contains("secret-value"));
    }

    let ny = create_with_root(
        &root,
        &["en"],
        "US",
        "America/New_York",
        "h12",
        "48.2.3",
        "2024a",
    )
    .unwrap();
    let folded = Instant::parse("2024-11-03T05:30:00Z").unwrap();
    let rendered = bundle
        .translate(
            &ny,
            "bools",
            &[
                ("flag", Argument::Boolean(true)),
                ("at", Argument::Instant(&folded)),
            ],
        )
        .unwrap()
        .text;
    assert!(rendered.contains("-04:00"), "{rendered}");
}
