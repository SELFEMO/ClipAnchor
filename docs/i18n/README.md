# ClipAnchor Extension Language Pack Guide

This guide explains how to create a language pack manually.

## 1. Use the English source as the authority

Open:

```text
src/locales/en.js
```

Copy every key in its `messages` object. Translate only the string values.

## 2. Start from the template

Copy:

```text
docs/i18n/language-pack.template.json
```

Rename it to a BCP 47-style language tag, for example:

```text
fr.json
pt-BR.json
sr-Latn.json
zh-TW.json
```

Use `-`, not `_`.

## 3. Keep placeholders unchanged

Use the `messages` object in `src/locales/en.js` to find all placeholders for each key. These are just a few examples of placeholders that ClipAnchor fills in at runtime.

```text
{language}
{count}
{error}
{days}
{size}
{favorites}
{preview}
{position}
{shortcut}
```

Quick Entry uses `{position}` for a snippet’s position in the panel and `{shortcut}` for the key combination to paste manually.

You may move placeholders to suit the word order of your translation. Keep each placeholder's spelling, braces and number of occurrences identical to the English message.

## 4. Validate JSON

Requirements:

- UTF-8 encoding
- no comments
- no trailing commas
- double-quoted keys and strings
- valid escape sequences
- `messages` contains string-to-string pairs

## 5. Install the pack

Go to **Settings → Appearance → Open language folder**. Copy the completed file into the folder that opens (`locales/` inside the active data directory).

Return to Settings and click **Reload language files** beside **Open language folder**. ClipAnchor rescans the active directory immediately without restarting.

## 6. Update detection

ClipAnchor compares:

- missing keys;
- the current English-source fingerprint with `source_hash`;
- the current translation fingerprint with `translation_hash`;
- retired keys that no longer exist in English.

When an external edit changes a translation, ClipAnchor marks the entry as manually modified so an automatic incremental update does not silently overwrite it.
