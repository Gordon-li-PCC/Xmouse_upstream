# Windows 签名与“未知发布者”

## 可以自己签名

Authenticode 签名由开发者自己执行。区别在于所用证书是否被目标电脑信任：

- 自签证书可以验证文件由该密钥签出且未被修改，适合内部测试。其他电脑默认不信任它；它不会自动获得公众认可的发布者身份或 SmartScreen 信誉。
- 公开发行通常申请受信任证书机构的代码签名证书，或使用适合自身资格的受信任签名服务，再由自己的发布流程完成签名和时间戳。是否签发、身份显示、密钥存储和费用由服务提供方决定。

SmartScreen 的应用/证书信誉与 UAC 的发布者提示不同。有效签名有助于验证身份，但新发布程序仍可能出现信誉提醒；不保证签完立刻消失。不要通过关闭安全功能或自动安装根证书来处理公众发行。

## 当前程序

本次 1.0.0 发行选择使用 `CN=Gordon-li-PCC` 的自签名代码签名证书。私钥保存在维护者的 Windows 个人证书存储中，不可导出；不放进源码或发行 ZIP，也不自动安装到受信任根或发布者存储。此签名不等于公共可信证书，Windows 的信任或信誉提醒仍可能出现。

如果蓝色的 Microsoft Defender SmartScreen 窗口显示“发布者未知”，不代表 EXE 一定没有签名。自签名的身份没有受信任证书机构背书，SmartScreen 仍可能这样显示；把 EXE 的公司名称改成 GitHub 用户名，也不会改变系统信任。可右键 `XStreamPad.exe` →“属性”→“数字签名”，检查是否存在 `Gordon-li-PCC` 签名及时间戳。若完全没有“数字签名”页，应检查是否打开了旧版或未签名文件。公众发行中要获得可验证的受信任发布者身份，需要受信任的代码签名证书；即使证书受信任，应用信誉提醒仍可能出现。

在 Windows 上可明确运行 `tools/new-local-signing-certificate.ps1` 为自己的本机创建或复用相应测试证书，再将返回的 Thumbprint 传给签名脚本。常规构建不会自动执行此操作。

构建嵌入 `asInvoker`，普通启动不主动申请管理员权限。文件属性里的 CompanyName 只是描述文字，不是可信签名。本项目不含私钥或证书；没有提供证书时生成未签名 EXE。

如果每次启动都有 UAC 提权框，还应检查快捷方式/兼容性选项是否额外勾选了“以管理员身份运行”。修改 EXE、换图标、更新版本都必须在签名前完成；签名后修改 EXE 会破坏签名。

## 中国大陆个人申请：资格核验（2026-12-06）

本节是按维护者提供的“中国大陆、个人申请”情况核实的说明，不代表任何机构已经接受申请，也不代表已经取得证书或签完程序。服务的地域、价格和审核条件可能变动，申请时应再次确认。

| 方式 | 核验结果 | 对当前项目的影响 |
| --- | --- | --- |
| 自签测试证书 | 可自行免费生成，但其他电脑默认不信任 | 适合内部测试，不能作为公众受信任签名的替代品 |
| Microsoft Artifact Signing 公共可信签名 | 官方 quickstart 目前规定个人开发者须位于美国或加拿大；FAQ 也说明不接受免费、试用或赞助 Azure 订阅 | 当前中国大陆个人身份不符合公共可信申请地域要求；Private Trust 不等于公众可信 |
| SignPath Foundation 免费项目签名 | 官方条款要求项目使用 OSI 批准的开源许可证等，并须接受项目审核；签名证书主体是 SignPath Foundation | 当前继承的 CC BY-NC-SA 4.0 不符合其 OSI 许可证要求，不能只因公开 GitHub 源码就认定符合资格 |
| 商业 CA 的个人代码签名 | 例如 Certum 官方说明 Standard 可签发给个人或公司 | 可作为询价候选，但本次没有确认其是否接受中国大陆个人及所需材料、完整费用；购买前必须向签发方核实 |

目前没有核实到适合当前身份和项目许可证、且保证可申请的免费公众可信方案。免费项目服务也不一定向申请人交付可导出的证书或 PFX。不得为满足服务条件擅自替换上游许可证。

申请受信任签名通常需要：

1. 向签发机构提供真实个人身份与联系方式，并依其流程完成证件、地址等验证。具体材料由机构决定；证件、密码和私钥不应发送到聊天或提交 GitHub。
2. 明确证书中显示的发布者身份，以机构审核为准。程序名称、图标和 EXE 的 CompanyName 字段不会代替身份审核。
3. 准备机构支持的硬件密钥或云签名服务、相应签名工具，以及可能的订阅/证书费用。不要假定可以导出 PFX。
4. 身份验证和签名权限就绪后，连接本地发布流程，给最终 EXE 加 SHA-256 签名与时间戳，验证信任链，再重建发行 ZIP 和校验值。

现有 `tools/sign-release.ps1` 适用于可通过 Windows 证书存储访问的证书；云服务或部分硬件令牌可能需要额外集成。不能把脚本准备完成等同于正式签名完成。

本次核验的一手资料：

- Microsoft 申请地域与身份要求：https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart
- Microsoft 订阅、签名及 SmartScreen FAQ：https://learn.microsoft.com/en-us/azure/artifact-signing/faq
- SignPath Foundation 免费服务条件：https://signpath.org/terms
- Certum 产品及个人资格说明：https://www.certum.eu/en/code-signing-certificates/
- 上游许可证核验：见 `docs/LICENSE-PROVENANCE.zh-CN.md`。

## 已有证书时的执行步骤

在有 Windows SDK SignTool 的 Developer PowerShell 中，先使用发行方规定的方法导入/连接代码签名证书，然后执行：

```powershell
.\tools\sign-release.ps1 -File ".\dist\XStreamPad-1.0.0-windows-x64\XStreamPad.exe" -CertificateThumbprint "YOUR_40_HEX_CERTIFICATE_THUMBPRINT"
Get-AuthenticodeSignature ".\dist\XStreamPad-1.0.0-windows-x64\XStreamPad.exe"
signtool verify /pa /v ".\dist\XStreamPad-1.0.0-windows-x64\XStreamPad.exe"
```

也可以在打包时传 `-CertificateThumbprint`，脚本先签名，再计算 SHA-256。使用 SHA-256 文件摘要和 RFC 3161 时间戳；硬件密钥/云签名服务可能需要其专用签名命令。

## 仅本机测试的自签示例

以下为可选示例，不会在构建/打包时自动执行；只在你明确需要创建测试证书时运行：

```powershell
$testCodeSigningCert = New-SelfSignedCertificate -Type CodeSigningCert -Subject "CN=XStreamPad Local Test" -CertStoreLocation "Cert:\CurrentUser\My"
.\tools\sign-release.ps1 -File ".\dist\XStreamPad-1.0.0-windows-x64\XStreamPad.exe" -CertificateThumbprint $testCodeSigningCert.Thumbprint
```

未配置信任时，Windows 验证可能为 NotTrusted，这是自签证书的预期区别。不要把私钥、PFX、密码或测试证书提交 GitHub，也不要把测试签名当作面向所有用户的可信发布签名。

## 官方资料

- https://learn.microsoft.com/windows/win32/seccrypto/cryptography-tools
- https://learn.microsoft.com/windows/win32/seccrypto/signtool
- https://learn.microsoft.com/windows/win32/sbscs/application-manifests
- https://learn.microsoft.com/windows/security/operating-system-security/virus-and-threat-protection/microsoft-defender-smartscreen/
- https://learn.microsoft.com/powershell/module/pki/new-selfsignedcertificate
