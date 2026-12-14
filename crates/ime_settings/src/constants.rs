pub const SETTINGS_CLOSE_BUTTON_ID: usize = 2001;

pub const SETTINGS_SAVE_BUTTON_ID: usize = 2002;

pub const SETTINGS_RESET_BUTTON_ID: usize = 2003;

pub const SETTINGS_ROMAJI_RADIO_ID: usize = 2101;

pub const SETTINGS_KANA_RADIO_ID: usize = 2102;

pub const SETTINGS_KANA_LAYOUT_COMBO_ID: usize = 2103;

pub const SETTINGS_LIVE_CONVERSION_CHECK_ID: usize = 2104;

pub const SETTINGS_PREDICTION_CHECK_ID: usize = 2105;

pub const SETTINGS_LEARNING_CHECK_ID: usize = 2106;

pub const SETTINGS_SUPPRESS_LEARNING_CHECK_ID: usize = 2107;

pub const SETTINGS_DEBUG_LOG_CHECK_ID: usize = 2108;

pub const SETTINGS_USER_DICT_BUTTON_ID: usize = 2109;

pub const SETTINGS_TAB_ID_BASE: usize = 2301; // タブボタンのIDの基数

pub const SETTINGS_TAB_LABELS: [&str; 4] =
    ["入力方式", "変換・予測", "学習・プライバシー", "使い方"]; // タブの表示名

pub const SETTINGS_MARGIN: i32 = 28; // 画面端からの余白

pub const SETTINGS_TAB_TOP: i32 = 124; // タブストリップの上端

pub const SETTINGS_TAB_HEIGHT: i32 = 38; // タブの高さ

pub const SETTINGS_TAB_GAP: i32 = 4; // タブ間の間隔

pub const SETTINGS_CARD_TOP: i32 = 178; // カードの上端

pub const SETTINGS_TAB_DESCRIPTIONS: [&str; 4] = [
    "キーの割り当て方法を選びます。",
    "入力中の変換や予測の表示方法を設定します。",
    "変換履歴の学習とプライバシーを設定します。",
    "基本的なキー操作の早見表です。",
]; // タブの説明文

pub const SETTINGS_ANIM_TIMER_ID: usize = 3001; // アニメーション用タイマーのID

pub const SETTINGS_ANIM_INTERVAL_MS: u32 = 16; // アニメーションの間隔 (ミリ秒)

pub const WS_EX_LAYERED_STYLE: u32 = 0x0008_0000; // レイヤードウィンドウスタイル

pub const SHAPE_AA_SCALE: i32 = 4; // 図形のアンチエイリアス用スーパーサンプリング倍率

pub const SETTINGS_LAYOUT_JIS_ID: usize = 2401; // かな配列メニューのJIS配列ID

pub const SETTINGS_LAYOUT_US_ID: usize = 2402; // かな配列メニューのUS配列ID

pub const BS_AUTOCHECKBOX: u32 = 0x0003; // 自動チェックボックススタイル

pub const BS_AUTORADIOBUTTON: u32 = 0x0009; // 自動ラジオボタンスタイル

pub const WS_GROUP_STYLE: u32 = 0x0002_0000; // ラジオボタングループの開始スタイル

pub const SS_CENTERIMAGE_STYLE: u32 = 0x0200; // 静的テキストを垂直中央に配置するスタイル

pub const VK_TAB_KEY: usize = 0x09; // Tab キーの仮想キーコード

pub const VK_SPACE_KEY: usize = 0x20; // Space キーの仮想キーコード

pub const VK_LEFT_KEY: usize = 0x25; // ← キーの仮想キーコード

pub const VK_UP_KEY: usize = 0x26; // ↑ キーの仮想キーコード

pub const VK_RIGHT_KEY: usize = 0x27; // → キーの仮想キーコード

pub const VK_DOWN_KEY: usize = 0x28; // ↓ キーの仮想キーコード

pub const SETTINGS_WINDOW_WIDTH: i32 = 760;

pub const SETTINGS_WINDOW_HEIGHT: i32 = 660;
