# ClipAnchor Extension Language Pack Guide · 扩展语言包制作指南

[English](#english) | [简体中文](#简体中文)

## English

### 1. Use the English source as the authority

Copy every key in the `messages` object in [`src/locales/en.js`](../../src/locales/en.js). Translate only the string values.

### 2. Start from the template

Copy [`language-pack.template.json`](language-pack.template.json). The French sample covers only some messages. Remove `messages._comment`, fill in all the keys and update `code`, `label` and `native_name` for your language.

Name the file after its BCP 47 language tag. For example, use `fr.json`, `pt-BR.json`, `sr-Latn.json` or `zh-TW.json`. Use hyphens between subtags. The `code` must match the filename without `.json`.

### 3. Keep placeholders unchanged

Check each key in `src/locales/en.js` for placeholders. ClipAnchor fills in values like these at runtime.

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

### 4. Validate JSON

- Save valid UTF-8 JSON with double-quoted keys and strings. Omit comments and trailing commas.
- Keep the meaning of escapes such as `\n` and `\"`. All keys and values in `messages` must be strings.
- A manual pack can leave `message_status` empty. Keep API keys, clipboard content and other private data out of the file.

### 5. Install the pack

Go to **Settings → Appearance → Open language folder**. Copy the completed file into the folder that opens (`locales/` inside the active data directory).

Return to Settings, click **Reload language files** and select the new language. No restart is required.

### 6. Update detection

ClipAnchor checks for missing and retired keys. It compares the fingerprints of the English text and the translation with `source_hash` and `translation_hash`, respectively. Incremental updates preserve detected manual edits. Review those entries if the English text changes later.

## 简体中文

### 1. 以英文文案为准

复制 [`src/locales/en.js`](../../src/locales/en.js) 中 `messages` 对象的全部键名，只翻译对应的字符串值。

### 2. 从模板开始

复制 [`language-pack.template.json`](language-pack.template.json)。模板中的法语示例只包含部分文案。删除 `messages._comment`，补齐所有键，按目标语言填写 `code`、`label` 和 `native_name`。

用 BCP 47 语言标签命名文件，例如 `fr.json`、`pt-BR.json`、`sr-Latn.json` 或 `zh-TW.json`。各部分用连字符分隔。`code` 必须与去掉 `.json` 后的文件名一致。

### 3. 保留占位符

逐项核对 `src/locales/en.js` 里的占位符。ClipAnchor 会在运行时填入相应的值，常见示例如下。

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

「快捷键入」用 `{position}` 表示片段在面板中的位置，用 `{shortcut}` 表示手动粘贴的组合键。

可以按译文语序移动占位符，但每条译文中占位符的拼写、花括号和出现次数必须与英文原文一致。

### 4. 校验 JSON

- 使用 UTF-8 编码，键名和字符串使用双引号。不要添加注释或多余的末尾逗号。
- 保留 `\n`、`\"` 等转义的含义。`messages` 中的键和值都必须是字符串。
- 手工制作时可将 `message_status` 留空。请勿写入 API 密钥、剪贴板内容或其他私密数据。

### 5. 安装语言包

点击**设置 → 外观 → 打开语言目录**，将完成的文件复制到打开的目录中，即当前数据目录下的 `locales/`。

返回设置，点击**刷新语言文件**，选中新语言即可，无需重启。

### 6. 判断增量更新

ClipAnchor 会检查缺失和已删除的键，并将当前英文原文、译文的指纹分别与 `source_hash`、`translation_hash` 比较。增量更新会保留检测到的手工修改。如果对应的英文原文后来发生变化，请手动复核该条译文。
