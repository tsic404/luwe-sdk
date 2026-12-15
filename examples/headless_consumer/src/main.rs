use std::collections::BTreeMap;

use luwe_sdk_locale::{
    Argument, CatalogBundle, DateStyle, Decimal, Instant, Library, LocaleContext,
    NumberStyle, TimeStyle,
};

const SOURCE_CATALOG: &str = "luwe-sdk-catalog 1
syntax MF2 2.0
language en

message report.items
param count Int64
param when Instant
pattern+
.match {$count :number select=plural}
one {{One item at {$when}}}
other {{Many items at {$when}}}
* {{Many items at {$when}}}
end
";

fn main() {
    let version = Library::version();
    println!("crate={} api={}", version.crate_version, version.api_version);
    println!("mf2_syntax={}", version.mf2_syntax_version);
    println!("cldr={:?}", version.cldr_versions);
    println!("tzdb={:?}", version.tzdb_versions);

    let en = LocaleContext::create(
        &["en"],
        "US",
        "America/New_York",
        "h12",
        "48.2.3",
        "2024a",
    )
    .expect("create en context");
    let zh = LocaleContext::create(
        &["zh-Hans-CN", "en"],
        "CN",
        "Asia/Shanghai",
        "h23",
        "48.2.3",
        "2024a",
    )
    .expect("create zh context");

    println!("en.languages={:?}", en.resolved_languages());
    println!("zh.languages={:?}", zh.resolved_languages());

    let amount = Decimal::parse("1234.5").unwrap();
    let percent = Decimal::parse("0.045").unwrap();
    let folded = Instant::parse("2024-11-03T05:30:00Z").unwrap();
    let moment = Instant::parse("2026-06-01T00:30:00Z").unwrap();

    let en_number = en
        .format_number(&amount, NumberStyle::Currency, 2, Some("USD"))
        .unwrap();
    let zh_number = zh
        .format_number(&amount, NumberStyle::Decimal, 1, None)
        .unwrap();
    let percent_text = en
        .format_number(&percent, NumberStyle::Percent, 1, None)
        .unwrap();
    let en_date = en
        .format_date_time(&folded, DateStyle::Medium, TimeStyle::Short)
        .unwrap();
    let zh_date = zh
        .format_date_time(&moment, DateStyle::Medium, TimeStyle::Short)
        .unwrap();

    println!("en.number={}", en_number.text);
    println!("zh.number={}", zh_number.text);
    println!("en.percent={}", percent_text.text);
    println!("en.folded={}", en_date.text);
    println!("zh.date={}", zh_date.text);

    let mut catalogs = BTreeMap::new();
    catalogs.insert("en".to_string(), SOURCE_CATALOG.to_string());
    let loaded = CatalogBundle::load("en", &catalogs, "48.2.3").expect("load catalogs");
    let bundle = loaded.bundle.expect("bundle present");
    let translation = bundle
        .translate(
            &en,
            "report.items",
            &[
                ("count", Argument::Int64(2)),
                ("when", Argument::Instant(&folded)),
            ],
        )
        .unwrap();
    println!(
        "translation={} requested={} resolved={}",
        translation.text, translation.requested_language, translation.resolved_language
    );

    assert_eq!(en_number.text, "$1,234.5");
    assert_eq!(zh_number.text, "1,234.5");
    assert_eq!(percent_text.text, "4.5%");
    assert_eq!(en_date.text, "Nov 3, 2024, 1:30\u{202f}AM -04:00");
    assert_eq!(zh_date.text, "2026\u{5e74}6\u{6708}1\u{65e5} 08:30");
    assert_eq!(
        translation.text,
        "Many items at Nov 3, 2024, 1:30\u{202f}AM -04:00"
    );
    assert_eq!(translation.resolved_language, "en");
    println!("headless consumer ok");
}
