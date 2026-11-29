# Language files

SuperZip's interface can be translated with plain-text `.lang` files. English
is built in. Any other language is a `.lang` file you drop into the `langs`
folder.

## Installing a translation

1. In SuperZip, open **Settings → Language** and click **Open the langs
   folder**. This is `%APPDATA%\SuperZip\langs`, or `langs` next to
   `superzip.exe` in portable mode.
2. Copy `<Language>.lang` into it, for example `German.lang`.
3. Pick the language in **Settings → Language** and restart SuperZip.

Any string a file does not translate falls back to English.

## Format

```
[German]
Open = Öffnen
Extract = Entpacken
Add to archive with SuperZip... = Mit SuperZip zum Archiv hinzufügen...
Restart SuperZip to apply a new language. = SuperZip neu starten, um die Sprache zu übernehmen.
```

* One `key = value` per line, split at the first `=`.
* **The key is the English text** shown in the interface. Keys are matched
  case-insensitively, and may contain spaces and punctuation.
* Lines starting with `;` are comments. Lines starting with `[` (section
  headers) are skipped.
* `[br]` in a value becomes a line break.
* Files are read as UTF-8.

## Writing a new translation

Create `langs\<Language>.lang` and add lines for the strings you want to
translate. Partial files work, and unknown keys are ignored, so you can start
with the strings you see most often. The file name, without `.lang`, is the
name shown in the language list.

Translations are welcome as pull requests. Put the file in this `langs`
folder of the repository.
