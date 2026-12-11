# Simplified Chinese / English interface

This change is based on XMouse 1.2.1, commit
`85b0d697743f43a8451951f3205af855069d76c4`. It adds a language selector at the
top of the existing **More** page (**设置** in Chinese). It does not import the
XStreamPad application or its streaming implementation. The home status card described
below is adapted separately from XStreamPad 1.1.0.

## Use

Open **More → Language → Interface language** and select **中文** or **English**.
The change takes effect immediately and persists as the boolean `langEn` in
`settings.json` (`false` for Simplified Chinese, `true` for English). New settings
and older settings without this field default to Chinese; existing settings
keep their other values.

![Simplified Chinese settings](localization-settings-zh.png)

![English settings](localization-settings-en.png)

## Implementation

### Home status card (XStreamPad 1.1.0)

The top-left home card reuses the 1.1.0 layout: account state and name, selected console,
power and connection state, a gear-shaped settings button, and a controller-profile menu.
It uses the existing XMouse colours and adapts to the minimum window size. Long names
are truncated within the card, with the full name available on hover.

The src/home_status.rs module contains the card and its display model. The application
connects it to the existing console list and profile-save path; the original console,
Play and game controls remain available. Xbox player names are read asynchronously
through the 1.1.0 profile request, using XMouse's existing authentication client. The
request runs once per sign-in, does not block console discovery, and reports lookup
failure separately from sign-in state. Demonstration mode uses DemoPlayer without
making an account request. Names are kept in memory and are not added to settings.

Plugin accounts use that plugin's existing local configuration. A configured PSN
account ID is labelled **Account configured**, without claiming an authenticated PSN
session or displaying the Xbox user's name. Consoles awaiting pairing show **Pairing
required**. Account and console names are displayed literally; labels follow the
language selector.

![Chinese home card](home-status-zh.png)

![English home card](home-status-en.png)

### Controller combinations (XStreamPad 1.1.0)

The Keys page exposes **Combinations** in the keyboard panel and the List view's
Controller menu. Select at least two controller buttons and **Apply combination**.
The picker keeps a draft; Cancel does not modify the profile. Existing bindings
can add, remove or clear extra buttons under **Combined buttons**. Choosing a
single action clears the old combination.

The primary action retains its existing action field. Additional controller
buttons use an optional extraActions array, omitted when empty and defaulted
to empty for old profiles. Duplicates and invalid extra actions are normalized
out. Hold, Tap, Toggle and Turbo operate on all actions together; wheel events
queue a complete tap interval, including when another pulse shares a button.
This is simultaneous controller output from one physical input, without timed
sequences or multiple-input hotkeys. Labels follow the interface language and
the existing Xbox / PlayStation naming preference.

### Display translation

- `src/i18n/zh-CN.json` contains the Simplified Chinese display catalog.
- `src/i18n.rs` translates at rendering boundaries. It handles exact labels,
  formatted messages, nested reasons, padded labels and composite status lines.
  Unknown text and third-party diagnostic details pass through.
- Shared theme widgets and directly painted text use the same translation
  function. Already stored status messages therefore change language too.
- Action search accepts Chinese display names and original English names.
- Original action codes, protocol values and serialized profile contents retain
  their original format. Language switching does not rewrite profiles.
- Physical keyboard legends, product names, API identifiers, units and diagnostic
  logs retain their original spelling. Native file dialogs follow the operating
  system's language; their application-provided titles are translated.

Keep catalog placeholders unchanged when editing translations. Both named and
positional placeholders are supported; their formatting is already applied by
Rust before a message reaches the display translator.

## Font and license

`assets/fonts/NotoSansSC-Regular.ttf` is a static weight-400 instance generated
from Google Fonts' Noto Sans SC variable font. It is used as the Chinese fallback
for the existing font families, including headings and monospace text.

Font source:
<https://raw.githubusercontent.com/google/fonts/main/ofl/notosanssc/NotoSansSC%5Bwght%5D.ttf>

License source:
<https://raw.githubusercontent.com/google/fonts/main/ofl/notosanssc/OFL.txt>

The accompanying `NotoSansSC-OFL.txt` preserves the upstream copyright and SIL
Open Font License 1.1. The application's existing license is unchanged.

Recreating the static font with fontTools:

```python
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

font = TTFont("NotoSansSC-variable.ttf")
font = instantiateVariableFont(font, {"wght": 400}, inplace=True)
font.save("assets/fonts/NotoSansSC-Regular.ttf")
```

## Build and verify on Windows

Use Rust's MSVC toolchain, Visual Studio C++ Build Tools and CMake, as for the
original project. With CMake 4, the bundled Opus dependency needs the following
compatibility setting in the build environment:

```powershell
$env:CMAKE_POLICY_VERSION_MINIMUM = '3.5'
cargo test --locked
cargo build --locked --release --bin xmouse
```

The change does not modify `Cargo.toml`, `Cargo.lock`, or dependency sources.
Use `XMOUSE_CONFIG_DIR` to give a test run a separate configuration directory.
`XMOUSE_DEMO=1` and `XMOUSE_PAGE=more` open the original demonstration data and
the settings page for interface checks. These variables are for testing only.

## 中文说明

此改动基于原版 XMouse 1.2.1，新增简体中文界面，并在设置页顶部提供
“中文 / English”切换。切换即时生效，重启后仍保留；没有语言设置的旧配置
默认使用中文，其他设置继续保留。

翻译覆盖界面、内置游戏配置说明、键鼠和手柄操作、串流状态、账户、插件、
配对、下载及程序自身的常见错误提示。按键代码、协议和配置格式保持原样，
系统对话框与第三方返回的任意错误详情按各自语言显示。

中文字体及其许可证已随源码附带，编译无需重新下载字体。详细修改和验证
记录见 [修改日志](localization-changelog.md)。

首页左上角另复用了主软件 XStreamPad 1.1.0 的账户/主机状态面板，包含账号名、
主机电源及连接状态、齿轮设置入口和手柄方案切换。Xbox 玩家代号异步读取，
不影响主机查找；插件平台显示自己的账户配置状态。全部新增标签支持中英切换，
长名称在面板内截断并可悬停查看。

按键表另加入主软件 1.1.0 的“组合键”：一个键盘键或鼠标键同时触发多个手柄按钮，
例如 LB + RB。键盘图中选择按键后点“组合键”；列表视图在“手柄”下拉菜单选择。
至少勾选两个按钮才可应用，取消不改原配置。“组合按键”支持增减和清除附加按钮，
所有按钮共用原有按住、轻按、切换或连发模式。旧配置继续兼容；组合使用新增的可选
extraActions 数组保存，动作枚举与语言切换无关。
