# Translations

FlashCal's text lives in `src/i18n_gen.rs` (the five languages of FlashCal 1.3), `src/i18n.rs` (strings added since 2.0) and `src/i18n_zh.rs` (Simplified Chinese).

## Languages

| Language | Code | Status |
|---|---|---|
| Français | `fr` | Reviewed |
| English | `en` | Reviewed, the default of a new install |
| Español | `es` | Reviewed |
| Nederlands | `nl` | Reviewed |
| Português | `pt` | Reviewed |
| 简体中文 | `zh-Hans` | Its 18 key strings reviewed by [@gensm](https://github.com/gensm) in [issue #2](https://github.com/WissiW/FlashCal/issues/2); corrections to the others are welcome there; the default of a new install on a Windows displayed in Simplified Chinese |

Pick the language in Settings > Language. An upgrade keeps the language already chosen.

## Locale policy

- `zh-CN`, `zh-SG`, `zh-Hans`, `zh-Hans-*`, a bare `zh` and `zh-CHS` (an older Windows name) use Simplified Chinese (`zh-Hans`).
- `zh-TW`, `zh-HK`, `zh-MO`, `zh-Hant`, `zh-Hant-*` and `zh-CHT` keep English. FlashCal never shows Simplified Chinese to a Traditional Chinese reader. Traditional Chinese can come later as its own language.
- Text sent to other people (copied free slots) uses a language only once a native speaker approved those sentences. Simplified Chinese was approved in 2.0.13 (`有空 (GMT)：`, one line per day such as `- 12月23日 周三：09:00–10:00、14:15–15:03`). The Command Palette's free slots stay in English for a Chinese UI.
- Chinese text is drawn with the `zh-CN` locale, so Windows picks Microsoft YaHei UI (never a Japanese face for the same characters). No font is bundled.
- Dates: `12月23日 星期三` (headers), `12月23日 周三` (lists and sheets), `2026年12月` (month), 24-hour times, ranges `14:15–15:03`.

## Simplified Chinese glossary

The words of Outlook and Teams in Chinese, used everywhere in FlashCal.

| English | 简体中文 |
|---|---|
| Join | 加入 |
| Accept / Tentative / Decline | 接受 / 暂定 / 拒绝 |
| Out of office | 外出 |
| Free (status) | 空闲 (never 免费) |
| Busy | 忙碌 |
| Agenda (view) | 日程 |
| Day (view) | 日期 |
| Event | 日程 |
| Today / Tomorrow | 今天 / 明天 |
| All day | 全天 |
| Reminder | 提醒 |
| Sync / Last sync | 同步 / 上次同步 |
| Free slots (panel) | 空闲时段 |
| Free slots (copied text) | 有空 |
| Settings | 设置 |
| Search | 搜索 |
| Organizer / Attendees | 组织者 / 参与者 |
| Recurring | 重复 |
| ICS feed | ICS 订阅 |
| Open Outlook | 打开 Outlook |
| Copy | 复制 |

Style: short; 你 or no pronoun (never 您); full-width ，、。；：！？ in Chinese text; half-width parentheses; a space between Chinese and Latin letters or digits (`打开 Outlook`, `10 MB`); product names in English.

## Review status of Simplified Chinese

- 172 strings.
- Reviewed by a native speaker ([@gensm](https://github.com/gensm), [issue #2](https://github.com/WissiW/FlashCal/issues/2), FlashCal 2.0.13): the 18 strings of the native check and the copied free slots. Changed after the review: 日程 for events, 日期 (Day view), 重复 (recurring), 默认 (main calendar), 深红色 (Cranberry), 外出工作 (working elsewhere), 未回复 (not answered yet), 有空 (copied free slots) and 上次同步失败，数据截至 14:15. Kept as they were: 暂定, 上次同步：14:15, the attendees hint, ICS 订阅, 青色, 一 to 日 above the dates, the free-slot day line, 关闭 and the "answer not confirmed" message.
- Not reviewed yet: the other strings, and the 8 strings added in 2.0.13 (the header tooltip, the "still running" notification and the "shortcut taken" notification).
- Settings no longer marks Simplified Chinese as Beta (2.0.14), as on the Store listing. Wording feedback on any string is still welcome in [issue #2](https://github.com/WissiW/FlashCal/issues/2).

## How to send a correction

1. Open `src/i18n_zh.rs` and change the Chinese text of the string. Each line reads `key: <hash> => "中文",`. Keep the hash.
2. If you add a string in English, add its Chinese line too: a missing string does not build.
3. If you change an English string, the test `zh4_no_chinese_string_is_stale` fails and prints the new hash: check the Chinese, then paste the new hash. Until then FlashCal shows that string in English.
4. Run `cargo test` and open a pull request, with a screenshot if the length changed. Plain pull requests are fine; a translation platform may come later if more languages arrive.

Placeholders (`{}`, `{tz}`) must stay; the test `zh5_placeholders_match_english` checks them.

To look for text that is not translated or labels that clip in a longer language, the proof build (`cargo build --features proof`) has a pseudo-language: `--lang qps` (every string in brackets, 40 % longer, with Chinese filler).
