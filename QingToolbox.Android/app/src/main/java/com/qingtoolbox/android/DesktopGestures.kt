package com.qingtoolbox.android

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.Alignment
import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import kotlin.math.roundToInt
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import kotlin.math.abs

internal fun desktopFit(view: IntSize, w: Int, h: Int, fill: Boolean): DesktopZoom {
    if (!fill || view.width <= 0 || view.height <= 0) return DesktopZoom()
    val x = view.width.toFloat() / w
    val y = view.height.toFloat() / h
    return DesktopZoom((maxOf(x,y) / minOf(x,y)).coerceAtMost(6f))
}

internal data class DesktopZoom(val scale: Float = 1f, val pan: Offset = Offset.Zero) {
    fun bounds(view: IntSize, w: Int, h: Int): IntRect {
        val ratio = minOf(view.width.toFloat()/w,view.height.toFloat()/h)*scale
        val width = (w*ratio).roundToInt()
        val height = (h*ratio).roundToInt()
        val x = ((view.width-width)/2f+pan.x).roundToInt()
        val y = ((view.height-height)/2f+pan.y).roundToInt()
        return IntRect(x,y,x+width,y+height)
    }
    fun transform(center: Offset, delta: Offset, ratio: Float, viewport: Offset, fitted: Offset): DesktopZoom {
        val z = (scale * ratio).coerceIn(1f, 6f)
        val target = center + delta - (center - pan) * (z / scale)
        val limit = (fitted * z - viewport) / 2f
        fun clamp(x: Float, bound: Float) = if (bound <= 0) 0f else x.coerceIn(-bound,bound)
        return DesktopZoom(z, Offset(clamp(target.x,limit.x),clamp(target.y,limit.y)))
    }
}

internal fun wheelGesture(a: Offset, b: Offset, slop: Float): Boolean {
    val moving = if (a.getDistance() > b.getDistance()) a else b
    return minOf(a.getDistance(),b.getDistance()) < slop &&
        abs(moving.y) > slop * 1.5f && abs(moving.y) > 2 * abs(moving.x)
}

@Composable
internal fun DesktopImage(viewer: DesktopViewer, reset: Int, fill:Boolean) {
    val haptic = LocalHapticFeedback.current
    val (w,h) = viewer.dimensions
    if (w <= 0 || h <= 0) return
    BoxWithConstraints(Modifier.fillMaxSize().clipToBounds()) {
        var zoom by remember(w,h,constraints,reset,fill) {
            mutableStateOf(desktopFit(IntSize(constraints.maxWidth,constraints.maxHeight),w,h,fill))
        }
        viewer.avc?.let { video -> key(video) {
            AndroidView(factory={ context ->
                SurfaceView(context).apply {
                    holder.addCallback(object:SurfaceHolder.Callback {
                        override fun surfaceCreated(holder:SurfaceHolder) { video.surface=holder.surface }
                        override fun surfaceChanged(holder:SurfaceHolder,format:Int,width:Int,height:Int) {
                            video.surface=holder.surface
                        }
                        override fun surfaceDestroyed(holder:SurfaceHolder) {
                            if(video.surface===holder.surface) video.surface=null
                        }
                    })
                }
            },modifier=Modifier.align(Alignment.Center).aspectRatio(w.toFloat()/h).graphicsLayer {
                scaleX=zoom.scale
                scaleY=zoom.scale
                translationX=zoom.pan.x
                translationY=zoom.pan.y
            })
        }
        }
        Canvas(Modifier.fillMaxSize().pointerInput(viewer,w,h,constraints,reset,fill) {
            val viewport = Offset(size.width.toFloat(),size.height.toFloat())
            val center = viewport / 2f
            val fitted = Offset(w.toFloat(),h.toFloat()) * minOf(viewport.x/w,viewport.y/h)
            val slop = viewConfiguration.touchSlop
            awaitEachGesture {
                val first = awaitFirstDown()
                first.consume()
                var single = true
                var dragged = false
                var origin: Pair<Offset,Offset>? = null
                var wheel: Boolean? = null
                var remainder = 0f
                var held = false
                var canHold = viewer.control
                val deadline = first.uptimeMillis + viewConfiguration.longPressTimeoutMillis
                var time = first.uptimeMillis
                try {
                while (true) {
                    val event = if (canHold && single && !dragged) {
                        withTimeoutOrNull((deadline-time).coerceAtLeast(1L)) { awaitPointerEvent() }
                    } else awaitPointerEvent()
                    if (event == null) {
                        canHold = false
                        held = viewer.beginDrag()
                        if (held) haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                        continue
                    }
                    time = event.changes.first().uptimeMillis
                    val fingers = event.changes.filter { it.pressed }
                    if (event.changes.any { it.isConsumed }) break
                    event.changes.forEach { it.consume() }
                    if (fingers.isEmpty()) {
                        val up = event.changes.singleOrNull()
                        if (up != null && single && !dragged && !held && viewer.control &&
                            up.uptimeMillis-first.uptimeMillis < viewConfiguration.longPressTimeoutMillis &&
                            (up.position-first.position).getDistance() <= slop) viewer.click("tap")
                        break
                    }
                    if (fingers.size == 1) {
                        if (single && viewer.control) {
                            val finger = fingers.first()
                            val delta = if (dragged) finger.position - finger.previousPosition else {
                                val displacement = finger.position - first.position
                                if (displacement.getDistance() <= slop) continue
                                dragged = true
                                displacement
                            }
                            val display = fitted * zoom.scale
                            if (delta != Offset.Zero) viewer.move(Offset(delta.x/display.x,delta.y/display.y))
                        }
                        origin = null
                        continue
                    }
                    single = false
                    if (held) { viewer.endDrag(); held = false }
                    if (fingers.size != 2) { origin = null; continue }
                    val (a,b) = fingers
                    if (origin == null || !a.previousPressed || !b.previousPressed) {
                        origin = a.position to b.position
                        wheel = null
                        remainder = 0f
                        continue
                    }
                    val (startA,startB) = origin
                    val da = a.position-startA
                    val db = b.position-startB
                    if (wheel == null) {
                        if (maxOf(da.getDistance(),db.getDistance()) < slop*1.6f) continue
                        wheel = viewer.control && wheelGesture(da,db,slop)
                    }
                    if (wheel) {
                        val moving = if (da.getDistance() < db.getDistance()) b else a
                        remainder += moving.position.y - moving.previousPosition.y
                        val step = 24f * density
                        while (abs(remainder) >= step) {
                            val direction = if (remainder > 0) "up" else "down"
                            viewer.click(direction)
                            remainder += if (remainder > 0) -step else step
                        }
                    } else {
                        zoom = zoom.transform(event.calculateCentroid(false)-center,event.calculatePan(),event.calculateZoom(),viewport,fitted)
                    }
                }
                } finally {
                    if (held) viewer.endDrag()
                }
            }
        }) {
            val rect = zoom.bounds(IntSize(size.width.roundToInt(),size.height.roundToInt()),w,h)
            if(viewer.avc==null) {
                val bitmap = viewer.image ?: return@Canvas
                if (bitmap.width != w || bitmap.height != h) return@Canvas
                if(rect.width>0 && rect.height>0) {
                    drawImage(bitmap,dstOffset=IntOffset(rect.left,rect.top),dstSize=IntSize(rect.width,rect.height))
                    viewer.markDrawn(bitmap)
                }
            }
            val cursor = viewer.pointer
            translate(rect.left + cursor.x * (rect.width-1),rect.top + cursor.y * (rect.height-1)) {
                val u = density
                val arrow = Path().apply {
                    moveTo(0f,0f); lineTo(1*u,18*u); lineTo(5*u,14*u)
                    lineTo(9*u,22*u); lineTo(12*u,20*u); lineTo(8*u,12*u)
                    lineTo(14*u,12*u); close()
                }
                drawPath(arrow,Color.Black,style=Stroke(2*u))
                drawPath(arrow,Color.White)
            }
        }
        BoxWithConstraints(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.displayCutout.union(WindowInsets.systemBars))) {
            if(viewer.hudCorner!=2) DesktopHud(viewer,Modifier.align(
                if(viewer.hudCorner==0) Alignment.BottomStart else Alignment.BottomEnd))
            if (viewer.control) DesktopMouseButtons(viewer)
        }
    }
}
