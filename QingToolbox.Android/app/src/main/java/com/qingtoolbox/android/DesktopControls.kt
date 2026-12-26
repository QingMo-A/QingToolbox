package com.qingtoolbox.android

import android.app.Activity
import android.content.ContextWrapper
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import android.view.WindowManager
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.*
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.activity.compose.BackHandler
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.core.view.ViewCompat

internal fun desktopText(text: String): List<String>? {
    val value = text.replace("\r\n","\n").replace('\r','\n')
    if (value.isEmpty() || value.length > 4096 || value.any { it.isISOControl() && it != '\n' && it != '\t' }) return null
    val commands = mutableListOf<String>()
    var start = 0
    while (start < value.length) {
        var end = minOf(start+256,value.length)
        if (end < value.length && value[end-1].isHighSurrogate()) end--
        commands.add("text:" + value.substring(start,end))
        start = end
    }
    return commands
}

private enum class Panel { None, Phone, Keys }

@Composable
internal fun DesktopControls(name: String, viewer: DesktopViewer, close: () -> Unit, retry: (Boolean) -> Unit) {
    val activity = generateSequence(LocalContext.current) { (it as? ContextWrapper)?.baseContext }
        .filterIsInstance<Activity>().firstOrNull()
    DisposableEffect(activity) {
        val original = activity?.requestedOrientation
        activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        val window = activity?.window
        val softMode = window?.attributes?.softInputMode
        val cutout = if (android.os.Build.VERSION.SDK_INT >= 28) window?.attributes?.layoutInDisplayCutoutMode else null
        if (window != null && android.os.Build.VERSION.SDK_INT >= 28) {
            window.attributes = window.attributes.apply {
                layoutInDisplayCutoutMode = if (android.os.Build.VERSION.SDK_INT >= 30)
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                else WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            }
        }
        window?.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING)
        onDispose {
            if (window != null && cutout != null && android.os.Build.VERSION.SDK_INT >= 28)
                window.attributes = window.attributes.apply { layoutInDisplayCutoutMode = cutout }
            if (softMode != null) window.setSoftInputMode(softMode)
            if (original != null) activity.requestedOrientation = original
        }
    }
    val landscape = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    var qualityOpen by remember(viewer) { mutableStateOf(false) }
    var toolbar by remember(viewer) { mutableStateOf(false) }
    var fill by remember(viewer) { mutableStateOf(false) }
    val quality = viewer.quality
    DisposableEffect(activity, quality.fps, viewer.ended) {
        val window = activity?.window
        val originalRate = window?.attributes?.preferredRefreshRate ?: 0f
        if (window != null && !viewer.ended) {
            window.attributes = window.attributes.apply { preferredRefreshRate = quality.fps.toFloat() }
        }
        onDispose {
            if (window != null) window.attributes = window.attributes.apply { preferredRefreshRate = originalRate }
        }
    }
    val view = LocalView.current
    DisposableEffect(activity, view) {
        val controller = activity?.window?.let { WindowCompat.getInsetsController(it,view) }
        val bars = WindowInsetsCompat.Type.systemBars()
        val previous = controller?.systemBarsBehavior
        val insets = ViewCompat.getRootWindowInsets(view)
        controller?.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        controller?.hide(bars)
        val focus = android.view.ViewTreeObserver.OnWindowFocusChangeListener { focused ->
            if (focused) controller?.hide(bars)
        }
        view.viewTreeObserver.addOnWindowFocusChangeListener(focus)
        onDispose {
            view.viewTreeObserver.removeOnWindowFocusChangeListener(focus)
            if (previous != null) controller.systemBarsBehavior = previous
            for (type in listOf(WindowInsetsCompat.Type.statusBars(),WindowInsetsCompat.Type.navigationBars())) {
                if (insets?.isVisible(type) != false) controller?.show(type)
            }
        }
    }
    var panel by remember(viewer) { mutableStateOf(Panel.None) }
    var reset by remember { mutableIntStateOf(0) }
    var error by remember(viewer) { mutableStateOf("") }
    fun toggle(p: Panel) {
        panel = if (panel == p) Panel.None else p
        error = ""
    }
    if (viewer.ended) {
        AlertDialog(onDismissRequest=close, title={ Text(name) }, text={ Column {
            Text(viewer.status)
            if(viewer.offerJpeg) TextButton(onClick={retry(true)}) { Text("改用 JPEG 兼容模式连接") }
        } },
            confirmButton={ TextButton(onClick={ retry(false) }) { Text("重新连接") } },
            dismissButton={ TextButton(onClick=close) { Text("退出") } })
        return
    }
    BackHandler {
        when {
            qualityOpen -> qualityOpen = false
            panel != Panel.None -> panel = Panel.None
            toolbar -> toolbar = false
            else -> close()
        }
    }
    key(landscape) {
        Surface(Modifier.fillMaxSize(), color=Color(0xff0d1118), contentColor=Color.White) {
            Box(Modifier.fillMaxSize().background(Color.Black), contentAlignment=Alignment.Center) {
                val ready = viewer.dimensions != IntSize.Zero
                if (!ready) Column(horizontalAlignment=Alignment.CenterHorizontally) {
                    CircularProgressIndicator(Modifier.size(26.dp),color=Mint,strokeWidth=2.dp)
                    Text(viewer.status,Modifier.padding(12.dp),fontSize=13.sp)
                } else DesktopImage(viewer,reset,fill)
                Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.systemBars.union(WindowInsets.displayCutout))) {
                if (toolbar || !ready || panel == Panel.Phone) {
                Row(Modifier.align(Alignment.TopCenter).padding(6.dp).widthIn(max=520.dp).fillMaxWidth()
                    .background(Color(0xe01b2533),RoundedCornerShape(24.dp)).padding(horizontal=4.dp),
                    verticalAlignment=Alignment.CenterVertically) {
                    Box(Modifier.padding(horizontal=6.dp).size(7.dp).background(
                        if (ready) Mint else Color(0xffffc576), CircleShape))
                    Text(if (viewer.control || !ready) name else "$name · 仅观看", Modifier.weight(1f),
                        maxLines=1, overflow=TextOverflow.Ellipsis, fontSize=13.sp, fontWeight=FontWeight.SemiBold)
                    if (viewer.control && panel == Panel.Phone) {
                        val clipboard = LocalClipboardManager.current
                        Tool(Icons.Rounded.ContentPaste,"粘贴") {
                            val parts = clipboard.getText()?.text?.let(::desktopText)
                            error = when {
                                parts == null -> "无有效文本或超过 4096 字符"
                                !viewer.sendAll(parts) -> "输入队列已满"
                                else -> ""
                            }
                        }
                    }
                    if (ready) {
                        Surface(onClick={ qualityOpen = !qualityOpen }, shape=RoundedCornerShape(18.dp),
                            color=if (qualityOpen) Mint else Color(0xff1d2b35),
                            contentColor=if (qualityOpen) Color.Black else Mint) {
                            Row(Modifier.padding(horizontal=10.dp,vertical=6.dp), verticalAlignment=Alignment.CenterVertically) {
                                Icon(Icons.Rounded.Tune,"画质",Modifier.size(16.dp))
                                Text("  ${viewer.actualFps} FPS",fontSize=12.sp,fontWeight=FontWeight.SemiBold,maxLines=1)
                            }
                        }
                    }
                    Tool(Icons.Rounded.ScreenRotation,if (landscape) "竖屏" else "横屏") {
                        activity?.requestedOrientation = if (landscape) ActivityInfo.SCREEN_ORIENTATION_PORTRAIT else ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                    }
                    Tool(Icons.Rounded.CenterFocusStrong,"复位") { fill=false; reset++ }
                    Tool(Icons.Rounded.Close,"退出",Color(0xffff9999)) { close() }
                }
                }
                if (error.isNotEmpty()) Text(error,Modifier.align(Alignment.TopCenter).padding(top=58.dp).background(Color.Black),color=Color(0xffff9999),fontSize=12.sp)
                // Keep the desktop at full size. Measure the keyboard first and center
                // the tools only in the space above it, including system IME insets.
                Column(Modifier.fillMaxSize().imePadding()) {
                BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
                    val compactTools = maxHeight < 140.dp
                    if (ready) Surface(Modifier.align(Alignment.CenterEnd).padding(end=5.dp),
                        color=Color(0xe01b2533),shape=RoundedCornerShape(22.dp)) {
                        val tools: @Composable () -> Unit = {
                            Tool(Icons.Rounded.MoreHoriz,"远控工具栏",if(toolbar) Mint else Color.White) {
                                if (panel == Panel.Phone) panel = Panel.None
                                toolbar = !toolbar
                            }
                            if (viewer.control) {
                            Tool(Icons.Rounded.Edit,"手机输入法",if(panel==Panel.Phone) Mint else Color.White) { toggle(Panel.Phone) }
                            Tool(Icons.Rounded.Keyboard,"电脑键盘",if(panel==Panel.Keys) Mint else Color.White) { toggle(Panel.Keys) }
                            }
                        }
                        if (compactTools) Row { tools() } else Column { tools() }
                    }
                }
                if (viewer.control && panel == Panel.Phone) key(viewer) {
                    DesktopIme { actions ->
                        val ok = actions.isNotEmpty() && viewer.sendAll(actions)
                        error = if (ok) "" else "输入过长或队列已满"
                        ok
                    }
                }
                if (viewer.control && panel == Panel.Keys) Column(Modifier.fillMaxWidth()
                    .heightIn(max = (LocalConfiguration.current.screenHeightDp * .52f).dp)
                    .background(Color(0xf20d1118))) {
                    DesktopKeys { key ->
                        error = if (viewer.send(key)) "" else "按键排队中，请稍后再试"
                    }
                }
                }
                if (qualityOpen) {
                    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha=.25f)).clickable { qualityOpen=false })
                    StreamSettings(viewer,Modifier.align(Alignment.TopEnd).padding(8.dp),retry,fill,
                        { fill=it; reset++; toolbar=false; qualityOpen=false }) { qualityOpen=false }
                }
                }
            }
        }
    }
}

private val Mint = Color(0xff77e3cc)

// No pointer handler here: gestures and draggable mouse buttons keep priority.
@Composable
internal fun DesktopHud(viewer:DesktopViewer,modifier:Modifier) {
    val avc=viewer.avc!=null
    val warn=avc && (viewer.lossPercent>=2 || viewer.controlMs>=80)
    Row(modifier.padding(horizontal=8.dp,vertical=4.dp)
        .background(Color(0xc20b121c),RoundedCornerShape(12.dp))
        .padding(horizontal=9.dp,vertical=3.dp),verticalAlignment=Alignment.CenterVertically) {
        Box(Modifier.size(6.dp).background(if(warn) Color(0xffffbf66) else Mint,CircleShape))
        Text("  ${if(avc) "H.264" else "JPEG"}  ·  ${viewer.actualFps} FPS",color=Color.White,
            fontWeight=FontWeight.SemiBold,fontSize=10.sp,lineHeight=14.sp,maxLines=1)
        if(!viewer.compactHud) {
            val delay=if(avc && viewer.controlMs>=0) "  ·  ${viewer.controlMs} ms" else ""
            Text("  ·  ${viewer.mbps} Mbps$delay",color=if(warn) Color(0xffffbf66) else Mint,
                fontSize=10.sp,lineHeight=14.sp,maxLines=1,overflow=TextOverflow.Ellipsis)
        }
    }
}

@Composable
private fun Tool(icon: ImageVector, label: String, tint: Color=Color.White, click: () -> Unit) {
    IconButton(onClick=click,modifier=Modifier.size(44.dp)) {
        Icon(icon,label,Modifier.size(21.dp),tint=tint)
    }
}

@Composable
private fun StreamSettings(viewer: DesktopViewer, modifier: Modifier, retry:(Boolean)->Unit,
                           fill:Boolean, setFill:(Boolean)->Unit, close: () -> Unit) {
    val q = viewer.quality
    val size = viewer.dimensions
    Surface(modifier.widthIn(max=328.dp).fillMaxWidth(), color=Color(0xff141e2a),
        contentColor=Color.White,shape=RoundedCornerShape(20.dp),border=BorderStroke(1.dp,Color(0xff334254))) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal=14.dp).padding(bottom=12.dp)) {
            Row(verticalAlignment=Alignment.CenterVertically) {
                Text("画面设置",Modifier.weight(1f),fontWeight=FontWeight.Bold,fontSize=16.sp)
                Text("${size.width} × ${size.height}",color=Mint,fontSize=12.sp)
                Tool(Icons.Rounded.Close,"收起画质设置",click=close)
            }
            Row(Modifier.fillMaxWidth().background(Color(0xff0b131e),RoundedCornerShape(12.dp)).padding(vertical=8.dp)) {
                val stages = listOfNotNull(if (viewer.avc != null) "发送" to viewer.senderFps else null,
                    "接收" to viewer.receivedFps,"解码" to viewer.decodedFps,"绘制" to viewer.actualFps)
                for ((title,value) in stages) {
                    Column(Modifier.weight(1f),horizontalAlignment=Alignment.CenterHorizontally) {
                        Text("$value",fontSize=18.sp,fontWeight=FontWeight.Bold,color=Mint)
                        Text("$title FPS",fontSize=11.sp,color=Color(0xffafbfcd))
                    }
                }
            }
            Row(verticalAlignment=Alignment.CenterVertically) {
                Text("铺满屏幕",Modifier.weight(1f),fontSize=13.sp)
                Switch(checked=fill,onCheckedChange=setFill)
            }
            Text("等比放大，双指拖动查看边缘。复位可恢复完整桌面。",fontSize=11.sp,color=Color(0xffafbfcd))
            Text("角落状态栏",Modifier.padding(top=8.dp),fontSize=12.sp,color=Color(0xffbdcbdc))
            Row(horizontalArrangement=Arrangement.spacedBy(5.dp)) {
                listOf("左下","右下","隐藏").forEachIndexed { i,label ->
                    TextButton(onClick={viewer.hudCorner=i},modifier=Modifier.weight(1f)) {
                        Text(label,color=if(viewer.hudCorner==i) Mint else Color.White)
                    }
                }
                TextButton(onClick={viewer.compactHud=!viewer.compactHud},enabled=viewer.hudCorner!=2) {
                    Text(if(viewer.compactHud) "展开" else "精简",color=Mint)
                }
            }
            if (viewer.adjustable) {
                Choices("分辨率上限",listOf(1280,1920,2560),q.width) { viewer.changeQuality(q.copy(width=it)) }
                Choices("目标帧率",listOf(30,60,90,120),q.fps) { viewer.changeQuality(q.copy(fps=it)) }
            } else Text("请更新电脑端以切换画质",fontSize=12.sp)
            Text(if(viewer.avc!=null) "H.264 硬解 · UDP · ${viewer.mbps} Mbps" else "JPEG · TCP 兼容模式",
                Modifier.padding(top=8.dp),fontSize=12.sp,color=Mint)
            if(viewer.avc!=null) {
                var slider by remember { mutableFloatStateOf(viewer.appliedRate.coerceIn(10,100).toFloat()) }
                Text("目标 ${viewer.appliedRate} Mbps · 缺帧 ${viewer.lossPercent}% · 控制往返 ${if(viewer.controlMs<0) "—" else viewer.controlMs} ms",fontSize=11.sp,color=Color(0xffafbfcd))
                Row(verticalAlignment=Alignment.CenterVertically) {
                    Text("自动调节码率",Modifier.weight(1f),fontSize=13.sp)
                    Switch(checked=viewer.manualRate==0,onCheckedChange={ auto ->
                        slider=viewer.appliedRate.coerceIn(10,100).toFloat()
                        viewer.manualRate=if(auto) 0 else slider.toInt()
                    })
                }
                if(viewer.manualRate!=0) {
                    Text("手动码率 · ${slider.toInt()} Mbps",fontSize=12.sp)
                    Slider(value=slider,onValueChange={slider=it},valueRange=10f..100f,steps=89,
                        onValueChangeFinished={viewer.manualRate=slider.toInt()})
                }
                TextButton(onClick={viewer.wantJpeg=true;close()}) { Text("切换至 JPEG 兼容模式",color=Mint) }
            } else TextButton(onClick={retry(false)}) { Text("重新连接并使用硬件加速",color=Mint) }
        }
    }
}

@Composable
private fun Choices(label: String, values: List<Int>, selected: Int, select: (Int) -> Unit) {
    Text(label,Modifier.padding(top=10.dp,bottom=4.dp),fontSize=12.sp,color=Color(0xffbdcbdc))
    Row(horizontalArrangement=Arrangement.spacedBy(6.dp)) {
        for (value in values) {
            Surface(selected=value==selected,onClick={ select(value) },modifier=Modifier.weight(1f),
                shape=RoundedCornerShape(10.dp),color=if(value==selected) Mint else Color(0xff243246),
                contentColor=if(value==selected) Color(0xff10232a) else Color.White) {
                Box(Modifier.heightIn(min=38.dp),contentAlignment=Alignment.Center) {
                    Text(when(value) { 1280 -> "720p"; 1920 -> "1080p"; 2560 -> "2K"; else -> value.toString() },
                        fontSize=13.sp,fontWeight=FontWeight.SemiBold)
                }
            }
        }
    }
}
