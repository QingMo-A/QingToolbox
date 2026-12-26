# Third-party notices

## Android remote viewer

The Windows package uses [scrcpy 5.1](https://github.com/Genymobile/scrcpy/releases/tag/v5.1) by Genymobile contributors. QingToolbox modifies the Windows client's input_manager.c for Windows IME commits, candidate placement and manual paste (scripts/remote-ime/input.patch). The Android server and runtime DLLs are from the upstream Windows distribution. See remote-engine/LICENSE.txt (Apache-2.0) and the upstream distribution for bundled dependency notices.

## Island model glyphs

Adapted from [LobeHub Icons 1.107.0](https://github.com/lobehub/lobe-icons/tree/c71762f85b4eb965f369de91a1063cd5cebbd623/packages/static-svg/icons). Brand marks belong to their respective owners.

MIT License

Copyright (c) 2023 LobeHub

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## Host dependencies

The Tauri host uses the following direct third-party packages. Their complete
license texts and transitive dependency versions are fixed by
`src-tauri/Cargo.lock` and `package-lock.json`.

| Package | Version | License / source |
| --- | --- | --- |
| Tauri | 2.11.5 | Apache-2.0 OR MIT — https://github.com/tauri-apps/tauri |
| Tauri single-instance plugin | 2.4.3 | Apache-2.0 OR MIT — https://github.com/tauri-apps/plugins-workspace |
| Tauri dialog plugin | 2.7.2 | Apache-2.0 OR MIT — https://github.com/tauri-apps/plugins-workspace |
| Tauri global-shortcut plugin | 2.3.2 | Apache-2.0 OR MIT — https://github.com/tauri-apps/plugins-workspace |
| Tauri autostart plugin | 2.5.1 | Apache-2.0 OR MIT — https://github.com/tauri-apps/plugins-workspace |
| zip | 2.4.2 | MIT — https://github.com/zip-rs/zip2 |
| getrandom | 0.3.4 | Apache-2.0 OR MIT — https://github.com/rust-random/getrandom |
| Vue | 3.5.42 | MIT — https://github.com/vuejs/core |
| Vite | 7.1.10 | MIT — https://github.com/vitejs/vite |
| mdns-sd | 0.21.0 | Apache-2.0 OR MIT — https://github.com/keeshastudios/mdns-sd |
| qpdf | 12.4.1 | Apache-2.0 — https://github.com/qpdf/qpdf |
| base64 | 0.22.1 | Apache-2.0 OR MIT — https://github.com/marshallpierce/rust-base64 |
| png | 0.17.16 | MIT OR Apache-2.0 — https://github.com/image-rs/image-png |

The native canary and native modules use Serde and serde_json under their
respective MIT or Apache-2.0 licenses. The Tauri host itself does not bundle
Everything, qpdf or another heavyweight runtime. Qing Launcher, Qing PDF and
QingTransfer are explicitly scoped module exceptions:
its package carries the fixed official Everything 1.4.1.1032 x64 portable
components, ES 1.1.0.37 and the SDK DLL under
`modules` branch: `modules/Launcher/third-party/Everything/`, together with `LICENSE.txt` and
`NOTICE.md`. The pinned component hashes and official source URLs are recorded
in that notice; the build does not download a moving `latest` dependency. The
native Launcher also uses `sha2` 0.10.9 (MIT OR Apache-2.0) for asset and
instance identity checks and `windows-sys` 0.61.2 (MIT OR Apache-2.0) only for
Windows clipboard/elevation APIs. The ZIP importer uses the fixed `zip` crate
only for package extraction; it is not a general filesystem bridge.

Qing PDF carries the official qpdf 12.4.1 Windows runtime under
`modules` branch: `modules/QingPdf/third-party/qpdf/`, including its `LICENSE.txt`, `NOTICE.md` and
`SHA256SUMS`; the build script verifies every copied file against the pinned
hashes. The host-owned device transfer uses the fixed `mdns-sd` 0.21.0 crate for DNS-SD discovery;
its transitive versions are recorded in `src-tauri/Cargo.lock`. No build
step downloads a moving `latest` runtime.

Text Tools uses the fixed `base64` 0.22.1 crate and `windows-sys` 0.61.2 for
bounded text conversion and Windows clipboard writes. Window Topmost reuses
`windows-sys` 0.61.2 only for its narrow window enumeration, cursor-pick and
`SetWindowPos` calls. PowerGuard uses only the Rust standard library for its
bounded TCP probes and system process invocation; it adds no third-party
runtime or network client.

Screen Pin uses the fixed `png` 0.17.16 crate (MIT OR Apache-2.0) for bounded
PNG encoding and reuses `windows-sys` 0.61.2 for its narrow GDI capture calls.
No image or screen-capture runtime is downloaded at build time.

## Qing Island

MIT License

Copyright (c) 2026 hicccc77

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:
The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.
THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
# 玻璃实现借鉴来源 / Glass design references

Qing Island 的 `src/gpu_glass.rs` 和 `src/glass.hlsl` 是面向本项目原生胶囊、生命周期及输入规则编写的 Rust / HLSL 实现。以下项目用于架构与效果思路借鉴，不表示直接安装其软件或获得作者背书。

## electron-liquid-glass — hicccc77

- 仓库：https://github.com/hicccc77/electron-liquid-glass
- 参考提交：`0684fe7fd74855e4b13bd3e8d7b6db40f91e132a`
- 许可证：MIT；原始版权及完整许可保留在 `electron-liquid-glass-LICENSE.txt`。
- 借鉴范围：DXGI Desktop Duplication → D3D11 → DirectComposition 的原生背景管线；分离高斯模糊、圆角 SDF、折射与边缘光照；背景与文字分别处理。
- 本项目差异：不引入 Electron/N-API；GPU 区域比较只回读四字节变化标志，避免简单丢弃与胶囊相同的脏矩形而漏掉真实更新；胶囊输入使用独立圆角窗口，隐藏后释放采集资源。

## liquidDX11 — poncippg-spec

- 仓库：https://github.com/poncippg-spec/liquidDX11
- 参考提交：`00c2b2b19eb5523abde473b2c08220326d4146d4`
- 借鉴范围：实时桌面玻璃、SDF 轮廓、折射和边缘高光的效果设计。
- 上游 README 声明其 `examples/example_win32_directx11/src`、脚本和项目文件中的原始代码为 MIT；Dear ImGui、FreeType、字体与图标分别保留原许可证。
- 此处仅研究效果思路，不复制或打包其 ImGui 控件、字体、图标、FreeType 或 Apple 素材。仓库根许可证属于 Dear ImGui（Omar Cornut），参考原文另保留在 `liquidDX11-root-LICENSE.txt`，不将其版权误标为本模块作者或液态玻璃原始代码作者。

## 平台资料

- https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/desktop-dup-api
- https://github.com/robmikh/Win32CaptureSample/issues/103

背景纹理仅在本机 GPU 内存中使用，不写入日志或文件，不上传。生产运行只允许回读变化标志；渲染目标像素读取仅编译到测试程序，用于对测试自行创建的窗口验证实时更新。
The MIT License (MIT)

Copyright (c) 2014-2026 Omar Cornut

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:
The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.
THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
