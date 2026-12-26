# 青影 · Qing Player

本地媒体支持多选目录（Ctrl / Shift），下拉菜单按目录筛选，播放队列使用当前筛选结果。偏好设置可选择队列靠左或靠右；窗口宽度至少 940 且高度至少 590 逻辑像素时显示缩略图，否则自动改用紧凑列表。工坊项目优先使用预览图，其他媒体使用系统缩略图，无法提取时显示类型图标。

Windows x64 独立播放器。运行本目录 build.ps1（需要工具箱的 Node、Rust MSVC 构建环境及 Inno Setup 6），安装包输出到 artifacts/qing-player。安装位置为 %LOCALAPPDATA%\Programs\QingPlayer，工具箱首页会检测该位置。按用户注册打开方式，不覆盖系统默认值。在偏好设置进入 Windows 默认应用，选择希望关联的扩展名。

Ctrl+O 打开文件，支持多选和拖放。空格播放/暂停，左右快进退 5 秒或切图，上下调音量，F 全屏，Esc 退出全屏/返回，句点逐帧。创意工坊读取本地 Steam 订阅目录 431960，不执行网页、脚本和场景工程。收藏、播放位置和目录存在当前用户的本机 WebView 数据里。

使用动态链接的 libmpv（Endpne.LibMPV.Windows 0.41.0），授权说明见随包 COPYING.LGPL-2.1.txt。依赖来源 https://www.nuget.org/packages/Endpne.LibMPV.Windows/0.41.0 ，上游源码 https://github.com/mpv-player/mpv 。本地构建；公开分发前须核对二进制及所含编解码器的许可证和对应源码。
