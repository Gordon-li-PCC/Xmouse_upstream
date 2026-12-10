# XMouse 上游许可证来源核验

核验日期：2026-12-06。

## 来源与结果

维护者提供的原始项目为 `https://github.com/thedarkcr0w/Xmouse`，作者署名为 darkcr0w / thedarkcr0w。

本次核查的上游 main 提交：`85b0d697743f43a8451951f3205af855069d76c4`。这个提交仅用于固定许可证核验依据，不代表当前派生程序的全部源码与该提交逐行对应。

- LICENSE：`https://github.com/thedarkcr0w/Xmouse/blob/85b0d697743f43a8451951f3205af855069d76c4/LICENSE`
- README 许可声明：`https://github.com/thedarkcr0w/Xmouse/blob/85b0d697743f43a8451951f3205af855069d76c4/README.md`
- Cargo.toml 许可字段：`https://github.com/thedarkcr0w/Xmouse/blob/85b0d697743f43a8451951f3205af855069d76c4/Cargo.toml`

上游 LICENSE 标题为 Attribution-NonCommercial-ShareAlike 4.0 International；README 明确声明 CC BY-NC-SA 4.0；Cargo.toml 的 license 字段为 `CC-BY-NC-SA-4.0`。

上游 LICENSE 与以下本地文件的 SHA-256 完全一致：

```text
e66c269d4819aaab34b49ef5220c4ddab6756f21bb5180761a4eb8561f2b7bbd
```

- 原目录 `LICENSE.txt`。
- 已有测试源码 `_build/xstreampad-gta6-test/LICENSE`。
- 本次整理的公开源码 `XStreamPad_build/LICENSE`。

因此，署名、非商业、相同方式共享这些条件源自上游；本次整理保留了原 LICENSE，没有新增这些限制。新增的 NOTICE 和第三方许可清单用于记录来源、修改及依赖许可。

## 对后续发布的影响

按 CC BY-NC-SA 4.0，在许可范围内再发布派生作品时需要保留适当署名、提供许可证链接、标明修改，并遵守非商业和相同方式共享条件。改名或只发布 EXE 都不会自动消除原有条件；代码签名也不会改变授权范围。商业用途或其他超出许可范围的使用，需要取得相应权利人的额外授权。

这里的 ShareAlike 不应被解读为 GPL 式的源码交付条款。Creative Commons 官方 FAQ 明确说明 CC 许可没有专门规定源码分发。因此，不能仅凭该条款声称后续每个版本都必须把可编译源码上传 GitHub。只发布 EXE 仍需遵守适用的许可条件。

CC BY-NC-SA 4.0 包含非商业限制，不属于 OSI 批准的开源许可证。公开源码不等于满足所有免费开源签名服务的申请条件，也不能据此擅自将上游许可改成 MIT 或其他许可证。

官方解释资料：

- CC BY-NC-SA 4.0 摘要及正文入口：`https://creativecommons.org/licenses/by-nc-sa/4.0/`
- Creative Commons FAQ 中的 “Can I apply a Creative Commons license to software?”：`https://creativecommons.org/faq/`
- SignPath Foundation 项目资格：`https://signpath.org/terms`
