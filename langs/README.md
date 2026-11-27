# Language files

SuperZip reads the same `.lang` format old superzip ships, so existing translations
can be dropped in without conversion.

## Using an existing old superzip translation

1. Create a `langs` folder next to `superzip.exe`.
2. Copy any `*.lang` file from `C:\Program Files\old superzip\langs` into it.
3. Restart SuperZip and pick the language in **Options → Settings → Language**.

SuperZip loads the file whose base name matches the selected language; the
interface falls back to English for any key the file does not define.

## Format

```
[My Language]              ; optional section / metadata line
&File = File
Open = Open
Extract = Extract
Extract to "{0}" = Extract to "{0}"
```

* One `key = value` per line, `;` or `#` starts a comment.
* The **key is the English string**. Lookups are done with the English UI text,
  so `Open = 打开` is enough to translate the Open button everywhere.
* Keys may contain spaces and punctuation (they are matched verbatim).
* `{0}`, `{1}` … are positional placeholders substituted at runtime.
* Files are read as UTF-8; a UTF-8 BOM is accepted.

## Adding a new language

Create `langs\<Language>.lang` (for example `langs\Klingon.lang`) with the lines
you want to override. Unknown keys are ignored, so a partial file is valid and
useful — translate what matters to you first.
