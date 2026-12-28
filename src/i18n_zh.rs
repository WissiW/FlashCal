//! Simplified Chinese (zh-Hans), a beta: the 18 strings of the native check reviewed in 2.0.13 (issue #2). Every string keeps the FNV-1a hash of the English it was translated
//! from: when that English changes, the string shows in English until someone re-checks the
//! Chinese and sets the new hash (the test `zh4_no_chinese_string_is_stale` prints it).
//! Struct literals: a string missing here does not build.

use crate::i18n::{EN_X, X};
use crate::i18n_gen::{DateFmt, EN, P, S};

/// FNV-1a 64 of the UTF-8 bytes
pub const fn fnv(s: &str) -> u64 {
    let b = s.as_bytes();
    let (mut h, mut i) = (0xcbf2_9ce4_8422_2325u64, 0);
    while i < b.len() { h ^= b[i] as u64; h = h.wrapping_mul(0x100_0000_01b3); i += 1; }
    h
}
/// The Chinese when `en` is still the English it was translated from, else `en`
pub const fn z(en: &'static str, h: u64, zh: &'static str) -> &'static str { if fnv(en) == h { zh } else { en } }

macro_rules! table {
    ($T:ident $name:ident from $en:ident, $stale:ident, $pairs:ident, $qps:ident; { $($f:ident: $h:literal => $zh:literal,)* } $($xf:ident: $xv:expr,)*) => {
        pub static $name: $T = $T { $($f: z($en.$f, $h, $zh),)* $($xf: $xv,)* };
        #[cfg(test)]
        fn $stale(out: &mut Vec<String>) { $(if fnv($en.$f) != $h { out.push(format!("{}: {:#018x}", stringify!($f), fnv($en.$f))); })* }
        #[cfg(test)]
        fn $pairs(out: &mut Vec<(String, &'static str, &'static str)>) { $(out.push((stringify!($f).to_string(), $en.$f, $zh));)* }
        /// the English through `q` (pseudo-localisation, dev builds); the tables as in English
        #[cfg(any(test, feature = "proof"))]
        pub fn $qps(q: &dyn Fn(&'static str) -> &'static str) -> $T { $T { $($f: q($en.$f),)* $($xf: $en.$xf,)* } }
    };
}

/// rows of the English tables: (key, index in the English table, hash of its English, Chinese)
static ZC: [(&str, usize, u64, &str); 7] = [("preset4", 0, 0xcf00d78fd5953f1c, "绿色"), ("preset8", 1, 0x05f6e2fd9831623f, "紫色"), ("preset1", 2, 0x8f450dd0b7bdb8cb, "橙色"), ("preset5", 3, 0x24b1dbfb1b2038bf, "青色"), ("preset9", 4, 0x270c16cfb7f12ef1, "深红色"), ("preset3", 5, 0x6baf78886c99db89, "黄色"), ("preset7", 6, 0xecf3d3a7c1693e2d, "蓝色")];
static ZS: [(&str, usize, u64, &str); 5] = [("busy", 0, 0x2a02d2a7e41d6700, "忙碌"), ("tentative", 1, 0x31b8bd34d2575849, "暂定"), ("free", 2, 0xa6895584d61478fb, "空闲"), ("oof", 3, 0x4eb806628439c1e0, "外出"), ("workingElsewhere", 4, 0x1bca92ca0e8ee45c, "外出工作")];
static ZR: [(&str, usize, u64, &str); 6] = [("organizer", 0, 0x163eda8ddbb113ba, "组织者"), ("accepted", 1, 0xe0d1d6bd81fc1980, "已接受"), ("tentativelyAccepted", 2, 0x31b8bd34d2575849, "暂定"), ("declined", 3, 0x9b6901ac422f46a7, "已拒绝"), ("notResponded", 4, 0x78636b92c1a3909c, "未回复"), ("none", 5, 0xcbf29ce484222325, "")];
static ZW: [(u64, &str); 7] = [(0xaf64004c860229b8, "一"), (0xaf64094c86023903, "二"), (0xaf640a4c86023ab6, "三"), (0xaf64094c86023903, "四"), (0xaf63fb4c86022139, "五"), (0xaf640e4c86024182, "六"), (0xaf640e4c86024182, "日")];

const fn zt(en: &'static [(&'static str, &'static str)], r: (&'static str, usize, u64, &'static str)) -> (&'static str, &'static str) { (r.0, z(en[r.1].1, r.2, r.3)) }

table! { S ZH from EN, stale_s, pairs_s, qps_s; {
    search_placeholder: 0x73ffd6fe83c32690 => "按日程、组织者或参与者搜索",
    today: 0x63d040e37887f17e => "今天",
    day: 0xe0955919920ee87d => "日期",
    agenda: 0xeffef28d71e60115 => "日程",
    add_event: 0xf521a48823934511 => "新建日程",
    calendars: 0x41727c629c41cc84 => "日历",
    free_slots: 0x58ea60502a3e74c2 => "空闲时段",
    free_slots_title: 0x6a255f7ffcbacb3e => "复制空闲时段",
    slot_mode_day: 0x38f4258648f052df => "当天",
    slot_mode_week: 0x12596d3fdcb3522c => "3 个工作日",
    work_hours: 0x589ce4f84b4fd19f => "工作时间",
    copy_slots: 0x1d0b96d1392e3343 => "复制空闲时段",
    slots_copied: 0x2353ea4b5530340a => "已复制空闲时段",
    no_free_slots: 0xa7dd76d770f48e91 => "此期间没有空闲时段。",
    show_declined: 0x876252a1d47e7d37 => "显示已拒绝的日程",
    settings: 0x9d8b8aa2b404c2c8 => "设置",
    theme: 0xaab875d8cfcfe712 => "主题",
    auto: 0xdb73788b3c975f16 => "自动",
    dark: 0xac895c732f350ac5 => "深色",
    light: 0x3b0ab4b52326316f => "浅色",
    language: 0xefcf950b3cc4fc3b => "语言",
    reminders: 0xe7e66ea68d4bf0f4 => "提醒",
    auto_start: 0xef8f5a226e4fb018 => "随 Windows 启动",
    shortcut: 0x469f51db741b0c54 => "全局快捷键",
    shortcut_hint: 0x7266dec9b24c9d14 => "单击以更改",
    shortcut_press: 0x9ec1ccc842ff0fce => "请按下快捷键…",
    shortcut_saved: 0xe800a64397852056 => "快捷键已更新：{}",
    shortcut_conflict: 0x64aaed11c5050581 => "快捷键已被占用",
    provider: 0x5f43af3669b1e098 => "来源",
    version_label: 0xf4122b220926be97 => "版本",
    check_update: 0x42cbd8dca939a9c7 => "检查更新",
    checking_update: 0xb78a66c8b3d23215 => "正在检查…",
    up_to_date: 0x564d1648b1ceee9f => "已是最新版本",
    update_available: 0x4cacf94cd1b5ad5a => "v{} 可用",
    update_check_failed: 0xb361634b14467687 => "无法检查更新",
    quit: 0x564842e043b2fd64 => "退出 FlashCal",
    open_outlook: 0xa99f044f8ddcb92e => "打开 Outlook",
    join_teams: 0x62b046853bd948b3 => "加入 Teams",
    join_meet: 0x71ac1566fd76b21c => "加入 Meet",
    join_zoom: 0xca8123ba738811c4 => "加入 Zoom",
    join_webex: 0x8d167d179bb559fe => "加入 Webex",
    join_short: 0x6c6bf3ea2ad3d219 => "加入",
    open_in_outlook: 0x45cc272c1fd7d4c7 => "在 Outlook 中打开",
    copy_link: 0x19172ed3838854fc => "复制链接",
    link_copied: 0x1f224cf8b88cb893 => "已复制链接",
    response: 0x751fa4f67d263a41 => "你的回复",
    accept: 0x13be1af9766661e9 => "接受",
    tentative: 0x31b8bd34d2575849 => "暂定",
    decline: 0x32322dc45e502559 => "拒绝",
    organizer: 0x163eda8ddbb113ba => "组织者",
    when: 0x48e186fb300e5464 => "时间",
    location: 0xee2fcaedf9743ec6 => "地点",
    calendar: 0xbb980b38227e171f => "日历",
    category: 0x079a052719914d71 => "类别",
    status: 0xad3e3c8146fc920f => "状态",
    attendees: 0x895319d35efd9b40 => "参与者",
    all_day: 0x42a2739aa4e71a46 => "全天",
    recurring: 0x059b148484791788 => "重复",
    live_now: 0x6fc848db534ec1df => "正在进行",
    in_minutes: 0xe724cccc230dcf0a => "{} 分钟后",
    no_events_day: 0x59c05f7802dd35ba => "当天没有日程",
    no_events_agenda: 0x840e712c8a9ce8f9 => "没有即将开始的日程",
    no_search_results: 0x6cbe6d0236614666 => "没有匹配的日程",
    synced_at: 0x716b0137bd2a7310 => "上次同步：{}",
    syncing: 0xeb4634a675ab28c4 => "正在同步…",
    sync_done: 0xa4d09ebc718f61ad => "日历已刷新",
    sync_already_running: 0xf9dc9bc6e80a06e2 => "同步已在进行中…",
    offline_cache: 0xe5cb7f10182fff32 => "本地缓存",
    create_heading: 0xf521a48823934511 => "新建日程",
    title_placeholder: 0x188534942d7a0b81 => "日程标题",
    attendees_placeholder: 0xc762c24c41aede39 => "参与者 (可选，邮箱用英文逗号分隔)",
    location_placeholder: 0x9768e3d07dbbaee5 => "地点 (可选)",
    teams_meeting: 0x7a6e97af17be4ccd => "Teams",
    more_in_outlook: 0x20790d6aa7d818da => "Outlook 中的更多选项",
    cancel: 0x2ceb11be2290bb1b => "取消",
    create: 0x382a2aa3984474dd => "创建",
    creating: 0x99775221d3003db4 => "正在创建…",
    created_ok: 0xe62d3e5d391ea461 => "已在 Outlook 中创建日程",
    rsvp_updated: 0xd5ac239dad5d4fd9 => "回复已保存",
    invalid_range: 0x3f1fb27a6c227680 => "结束时间必须晚于开始时间",
    default_cal: 0xe14ede3bc78d9599 => "默认",
    read_only: 0xc70cb5a0fb8377ea => "只读",
    ics_feeds: 0xbb7ab466ac4ef457 => "ICS 订阅",
    add_ics_link: 0xce9bc191d1f40e7b => "添加 ICS 订阅",
    manage_ics: 0x8d59ab2fec18aedd => "管理 ({})",
    manage_ics_zero: 0xf9aee319a006c9b4 => "添加",
    ics_empty: 0xfea0da6bfa152576 => "粘贴 .ics 订阅链接 (Google、iCloud、Outlook.com、Proton)，即可在此显示日历。",
    ics_url_placeholder: 0xe7e53e4450734d8f => "https://… 或 webcal://…",
    ics_name_placeholder: 0x1f222ad87493b6f5 => "名称 (可选，自动识别)",
    ics_color: 0x344ea8f4939cdc98 => "颜色",
    ics_privacy: 0xe639dcb75f60b9b2 => "链接已在此设备上加密",
    ics_privacy_tip: 0xdafa4e5d639d0ecb => "受 Windows DPAPI 保护 (仅限当前用户)",
    ics_add: 0xf9aee319a006c9b4 => "添加",
    ics_validating: 0x24d102fa83338c62 => "正在验证…",
    ics_added: 0x8ed9dd7dbc507544 => "已添加 ICS 订阅 ({} 个日程)",
    ics_added_zero: 0x75ae78e01eb5a278 => "已添加 ICS 订阅",
    ics_removed: 0x5bf1a94fcbb3b46e => "已移除 ICS 订阅",
    ics_change_color: 0xbca820dcc7f49c76 => "更改颜色",
    ics_delete: 0x811bae9efdcfd973 => "移除订阅",
    no_source_notice: 0x81bea54ea60f707b => "没有可用的日历来源。请添加 ICS 订阅或登录 Work IQ CLI。",
    pin_title: 0x1bae3148e580fdc5 => "始终置顶",
    refresh_title: 0xd09fe19a864a5b84 => "立即刷新",
}
    color_names: &[zt(EN.color_names, ZC[0]), zt(EN.color_names, ZC[1]), zt(EN.color_names, ZC[2]), zt(EN.color_names, ZC[3]), zt(EN.color_names, ZC[4]), zt(EN.color_names, ZC[5]), zt(EN.color_names, ZC[6])],
    weekdays_short: [z(EN.weekdays_short[0], ZW[0].0, ZW[0].1), z(EN.weekdays_short[1], ZW[1].0, ZW[1].1), z(EN.weekdays_short[2], ZW[2].0, ZW[2].1), z(EN.weekdays_short[3], ZW[3].0, ZW[3].1), z(EN.weekdays_short[4], ZW[4].0, ZW[4].1), z(EN.weekdays_short[5], ZW[5].0, ZW[5].1), z(EN.weekdays_short[6], ZW[6].0, ZW[6].1)],
    show_as_labels: &[zt(EN.show_as_labels, ZS[0]), zt(EN.show_as_labels, ZS[1]), zt(EN.show_as_labels, ZS[2]), zt(EN.show_as_labels, ZS[3]), zt(EN.show_as_labels, ZS[4])],
    resp_labels: &[zt(EN.resp_labels, ZR[0]), zt(EN.resp_labels, ZR[1]), zt(EN.resp_labels, ZR[2]), zt(EN.resp_labels, ZR[3]), zt(EN.resp_labels, ZR[4]), zt(EN.resp_labels, ZR[5])],
}

table! { X ZH_X from EN_X, stale_x, pairs_x, qps_x; {
    data_from: 0x59d6891e58d885b1 => "数据截至 {}",
    incomplete: 0xf0c61fdd440af065 => "不完整",
    sync_failed: 0x4ac2b32b317ba999 => "上次同步失败",
    quit_tray: 0x564842e043b2fd64 => "退出 FlashCal",
    ics_bad_url: 0xb8c155f30b4255b9 => "链接无效：仅支持公开的 https:// 或 webcal:// 链接",
    ics_duplicate: 0x1bc6575619a2f68c => "此 ICS 日历已添加",
    ics_not_calendar: 0x201a751e40245267 => "此链接未返回 .ics 日历",
    ics_too_big: 0xba98dfda66b24fcf => "日历过大 (最大 10 MB)",
    ics_too_complex: 0x821f652883ce1260 => "日历过于复杂：部分内容未读取",
    reminder_off: 0x302cbb19bf9a174a => "关闭",
    sync_incomplete: 0xa6a618cd72fde0ce => "同步不完整",
    ics_unreachable: 0xe9611437dea4c043 => "无法连接到 {}",
    ics_http: 0x8283965aabd9fc9d => "HTTP 错误 {}",
    finding_link: 0x5c9f62c2c8fc2c46 => "正在查找链接…",
    workiq_failed: 0xd7d4fb1c50179cfb => "Microsoft 365 同步失败",
    workiq_partial: 0xb2acc357d7a2f82b => "Microsoft 365：无法读取部分周的数据",
    not_synced: 0x631f31cdc9ad4184 => "{} 尚未同步，请刷新",
    copy_failed: 0xb310ff7cfdc78284 => "无法复制",
    open_failed: 0x9e16d8ac50d8cc02 => "无法打开链接",
    save_failed: 0x82f765f83f57ccf6 => "无法保存设置",
    rsvp_cancelled: 0xafc9d01fef94aa06 => "回复未发送：会议已取消",
    rsvp_moved: 0x9e9c28894676c289 => "回复未发送：会议时间已更改",
    rsvp_still_waiting: 0xaed275e05d109700 => "Outlook 尚未响应，仍在等待",
    rsvp_gone: 0x535fc407363237bf => "回复未发送：会议可能已改期或被删除",
    rsvp_unchecked: 0x74c544060c0cd4f7 => "回复未发送：无法检查日历，请刷新后重试",
    rsvp_expired: 0x8cd82a0232b99095 => "回复未能及时发送，请重试",
    rsvp_no_start: 0x46e6a102bdc33532 => "回复未发送：无法连接到 Microsoft 365，请重试",
    rsvp_unconfirmed: 0x76ff7f659f63c1ab => "无法确认回复是否已发送：请在 Outlook 中查看该会议",
    rsvp_sent: 0x1543baf35f993fb7 => "回复已发送",
    chat: 0x1d318e9d0ccba86b => "聊天",
    minutes: 0xec28a16ca52ade79 => "{} 分钟",
    dur_30: 0xd0cdcb6341f6f3b6 => "30 分钟",
    dur_60: 0x459f0f18184ab874 => "1 小时",
    date_input: 0x7786cdc6466d5586 => "%Y/%m/%d",
    tip_live: 0xdb1e377b4a387f6e => "FlashCal · 正在进行：",
    tip_clear: 0x493efd3a98aa20b1 => "FlashCal · 今天没有其他会议",
    tip_next: 0xc93cc4a4449ff591 => "({} 分钟后)",
    move_hint: 0x1040ddbe0c43aaba => "拖动以移动并保持打开",
    reopen_title: 0xde33389a4e77da6c => "FlashCal 仍在运行",
    reopen_how: 0x9969be0cc5eda8ee => "可通过时钟旁的 FlashCal 图标、{} 或再次启动 FlashCal 重新打开。",
    reopen_how_no_key: 0xdb1e0f27ce069e86 => "可通过时钟旁的 FlashCal 图标或再次启动 FlashCal 重新打开。",
    tray_tip: 0x4f6950794d34555a => "图标隐藏在 ^ 下？可在任务栏设置中显示。",
    taskbar_settings: 0xb5c6eb6e39c97d66 => "任务栏设置",
    hotkey_taken_title: 0xb6f446fce6acdeb5 => "{} 已被其他应用占用",
    hotkey_taken_body: 0xa3100816be030768 => "可通过时钟旁的 FlashCal 图标打开，或在 FlashCal 设置中更换快捷键。",
} }

/// CLDR zh: 12月23日 星期三 (header, agenda), 12月23日 周三 (search, sheet, free slots), 2026年12月
const MONTHS: [&str; 12] = ["1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月"];
const LONG: [&str; 7] = ["星期一", "星期二", "星期三", "星期四", "星期五", "星期六", "星期日"];
const SHORT: [&str; 7] = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];
pub static ZH_DATES: [DateFmt; 4] = [
    DateFmt { parts: &[P::Month, P::Day, P::Lit("日 "), P::Weekday], weekdays: LONG, months: MONTHS },
    DateFmt { parts: &[P::Month, P::Day, P::Lit("日 "), P::Weekday], weekdays: LONG, months: MONTHS },
    DateFmt { parts: &[P::Month, P::Day, P::Lit("日 "), P::Weekday], weekdays: SHORT, months: MONTHS },
    DateFmt { parts: &[P::Year, P::Lit("年"), P::Month], weekdays: ["", "", "", "", "", "", ""], months: MONTHS },
];

/// Strings whose English changed since their Chinese was reviewed, with the hash to set once re-checked
#[cfg(test)]
pub fn stale() -> Vec<String> {
    let mut v = vec![];
    stale_s(&mut v);
    stale_x(&mut v);
    for (name, en, src) in [("color_names", EN.color_names, &ZC[..]), ("show_as_labels", EN.show_as_labels, &ZS[..]), ("resp_labels", EN.resp_labels, &ZR[..])] {
        if en.len() != src.len() { v.push(format!("{name}: {} English rows, {} Chinese", en.len(), src.len())); }
        for (k, i, h, _) in src {
            match en.get(*i) { Some((ek, e)) if ek == k => { if fnv(e) != *h { v.push(format!("{name}.{k}: {:#018x}", fnv(e))); } } _ => v.push(format!("{name}.{k}: not at row {i} of the English table")) }
        }
    }
    for (i, (h, _)) in ZW.iter().enumerate() { if fnv(EN.weekdays_short[i]) != *h { v.push(format!("weekdays_short[{i}]: {:#018x}", fnv(EN.weekdays_short[i]))); } }
    v
}

/// (key, English, Chinese) of every string, for the placeholder check
#[cfg(test)]
pub fn pairs() -> Vec<(String, &'static str, &'static str)> {
    let mut v = vec![];
    pairs_s(&mut v);
    pairs_x(&mut v);
    for (name, en, src) in [("color_names", EN.color_names, &ZC[..]), ("show_as_labels", EN.show_as_labels, &ZS[..]), ("resp_labels", EN.resp_labels, &ZR[..])] {
        for (k, i, _, zh) in src { v.push((format!("{name}.{k}"), en[*i].1, *zh)); }
    }
    for (i, (_, zh)) in ZW.iter().enumerate() { v.push((format!("weekdays_short[{i}]"), EN.weekdays_short[i], *zh)); }
    v
}
