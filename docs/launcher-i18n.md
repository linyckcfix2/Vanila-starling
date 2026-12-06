# Launcher i18n: `starling.launcher.*`

The Android launcher (`crates/horizon-client/src/ha_launcher/`) draws its text from
string literals. This document describes the string tables added for it, so the
call sites can be wired to `crate::lang::get()` without inventing a second
translation mechanism.

## Where the keys live

| Piece | Location |
|---|---|
| Keys + source text | `crates/horizon-client/assets/horizon/lang/en_us.json` |
| Translations | the same directory, `<code>.json` |
| Lookup | `crate::lang::get("starling.launcher.…")` |

`Language::load` layers a language over `en_us`, so a key missing from a
translation falls back to English — adding keys to `en_us` never produces an
empty label.

## Key scheme

`starling.launcher.<slug>`, where `<slug>` is the English text lowercased with
runs of non-alphanumerics collapsed to `_` and truncated to 48 characters.

## What was added

914 keys, present in eight languages: `en_us`, `zh_cn`, `ja_jp`, `ko_kr`,
`de_de`, `fr_fr`, `es_es`, `ru_ru`.

Translations for `de_de`, `fr_fr`, `es_es`, `ru_ru` and `ko_kr` are
machine-assisted and need native review before release.

## Rules the tables follow

1. `{placeholder}` tokens are preserved verbatim (`{}`, `{name}`, `{error}`,
   `{:02}`, `{e:?}`, …); the count and order match the English source.
2. Brand names, code identifiers, paths and HTTP tokens stay in English.
3. Values never end up empty; a language that has not translated a key simply
   omits it.

## Wiring (follow-up)

```rust
use crate::lang;

text(&lang::get("starling.launcher.play"));
```

The launcher should set the language once at start (from the game's `lang:`
setting) so the shell and the game agree. A user-facing selector can follow,
which is what #787 asks for.

## Verifying a translation

```bash
python3 tools/verify_translations.py \
    --inventory lang/inventory.json \
    --translation lang/<code>.fragment.full.json
```

The script checks key coverage, placeholder parity and how many entries are
still identical to English (brand names and identifiers are expected).
