package com.qingtoolbox.android

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalConfiguration
import android.content.res.Configuration
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt

@Composable
internal fun BoxWithConstraintsScope.DesktopMouseButtons(viewer: DesktopViewer) {
    val diameter = 54.dp
    val width = constraints.maxWidth
    val height = constraints.maxHeight
    val prefs = LocalContext.current.getSharedPreferences("desktop_mouse", android.content.Context.MODE_PRIVATE)
    val wide = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    for (left in listOf(true,false)) {
        val key = "${viewer.peerId}:$wide:$left"
        var position by remember(key) { mutableStateOf(Offset(
            prefs.getFloat("$key:x",if (left) .08f else .92f).coerceIn(0f,1f),
            prefs.getFloat("$key:y",.9f).coerceIn(0f,1f))) }
        var moving by remember { mutableStateOf(false) }
        Box(Modifier.offset {
            IntOffset(((width-diameter.roundToPx()).coerceAtLeast(0)*position.x).roundToInt(),
                ((height-diameter.roundToPx()).coerceAtLeast(0)*position.y).roundToInt())
        }.size(diameter)
            .background(if (left && viewer.dragging) Color(0xff147964) else if (moving) Color(0xff266fee) else Color(0xb2182337),CircleShape)
            .border(1.dp,Color.White.copy(alpha=.55f),CircleShape)
            .pointerInput(viewer,width,height) {
                detectDragGesturesAfterLongPress(
                    onDragStart={ moving=true },onDragEnd={
                        moving=false
                        prefs.edit().putFloat("$key:x", position.x).putFloat("$key:y", position.y).apply()
                    },onDragCancel={ moving=false }
                ) { change, delta ->
                    change.consume()
                    position = Offset(
                        (position.x + delta.x/(width-size.width).coerceAtLeast(1)).coerceIn(0f,1f),
                        (position.y + delta.y/(height-size.height).coerceAtLeast(1)).coerceIn(0f,1f))
                }
            }.pointerInput(viewer,left) {
                detectTapGestures(
                    onDoubleTap=if (left) ({ _: Offset -> viewer.click("double") }) else null,
                    onTap={ viewer.click(if (left) "tap" else "right") }
                )
            },contentAlignment=Alignment.Center) {
            Text(if (left && viewer.dragging) "拖动中" else if (left) "左键" else "右键",color=Color.White,fontSize=13.sp)
        }
    }
}
