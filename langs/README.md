# Language files

SuperZip's interface is translated with plain-text `.lang` files. English is
built in. The `.lang` files in this folder are compiled into SuperZip, so
every download includes them. You can also add a language, or correct a
bundled one, by dropping a file into your own `langs` folder. No rebuild is
needed.

| File | Language | Direction |
| --- | --- | --- |
| `Arabic.lang` | العربية | right to left |
| `Chinese (Simplified).lang` | 简体中文 | |
| `Chinese (Traditional).lang` | 繁體中文 | |
| `French.lang` | Français | |
| `German.lang` | Deutsch | |
| `Hebrew.lang` | עברית | right to left |
| `Indonesian.lang` | Bahasa Indonesia | |
| `Japanese.lang` | 日本語 | |
| `Korean.lang` | 한국어 | |
| `Persian.lang` | فارسی | right to left |
| `Portuguese.lang` | Português (Brasil) | |
| `Russian.lang` | Русский | |
| `Spanish.lang` | Español | |

`English.lang` is not a translation. It is the **template**: every interface
string, generated from the source code.

## Choosing a language

Pick a language in **Settings → Language** or **Options → Language**. The
change applies at once, with no restart. On first start, SuperZip follows the
Windows display language if it has a translation for it. Otherwise it starts
in English.

## Adding or correcting a translation

1. In SuperZip, open **Settings → Language** and click **Save the English.lang
   template**. This writes `English.lang` to your `langs` folder and opens it.
   The folder is `%APPDATA%\SuperZip\langs`, or `langs` next to
   `superzip.exe` in portable mode.
2. Copy the template to `<Language>.lang`, for example `Dutch.lang`, and
   translate the text after each `=`. To correct a bundled translation, copy
   it from this folder instead. A file in your `langs` folder with the same
   name replaces the bundled one.
3. Pick the language in **Settings → Language**. To see your edits, pick
   English and then your language again.

Any string a file does not translate falls back to English. A partial file
works fine.

## Format

```
; A comment
@name = Deutsch
@locale = de
@direction = ltr

Open = Öffnen
Extract = Entpacken
Add to archive with SuperZip... = Mit SuperZip zum Archiv hinzufügen...
{} files selected = {} Dateien ausgewählt
Extracting {} to {} = Entpacke {0} nach {1}
```

* One `key = value` per line, split at the first `=`.
* **The key is the English text** shown in the interface, exactly as in
  `English.lang`. Keys are matched case-insensitively.
* `[br]` is a line break, in keys and values alike.
* `{}` is a value filled in by SuperZip, such as a number or a file name.
  Keep the same number of them. To change their order, number them: `{0}` is
  the first value in the English text, `{1}` the second, and so on.
* Lines starting with `;` are comments. Lines starting with `[` are ignored.
* Files are UTF-8, with or without a byte-order mark.

The header lines describe the language:

| Line | Meaning |
| --- | --- |
| `@name` | The language's own name, shown in the language list ("Deutsch") |
| `@locale` | Language tag, such as `de`, `pt-BR`, `zh-CN` or `zh-TW`. Used to match the Windows display language and to choose fonts. |
| `@direction` | `rtl` for right-to-left languages. If missing, it is guessed from the script. |

The file name, without `.lang`, is the language's English name.

## Right-to-left languages

For Arabic, Persian, Hebrew and other right-to-left languages, SuperZip mirrors
the window. The folder tree moves to the right, the preview pane to the left,
and rows, menus and dialogs run from right to left. Arabic and Persian text is
shaped (letters joined) and put in visual order automatically. Write the
translation in normal logical order, as you would type it.

## For developers

Interface text in the source goes through the macros in `src/i18n/mod.rs`:
`tr!("…")` for fixed text, `trf!("… {} …", value)` for text with values, and
`tk!("…")` to mark text that is translated later. Menu helpers (`mi`,
`submenu`, …) translate their labels themselves.

`cargo test` regenerates `English.lang` from those markers when it is out of
date. It also checks every bundled translation, for example that each `{}`
in a translation matches the English text. On CI an out-of-date template
fails the build, so commit the regenerated file along with your change.

Translations are welcome as pull requests. Put the file in this folder.
