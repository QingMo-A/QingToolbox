package com.qingtoolbox.android

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

private fun letters(s: String) = s.map { it.toString() to it.code }
private val rows = listOf(
    letters("1234567890"),
    letters("QWERTYUIOP"),
    letters("ASDFGHJKL") + ("⌫" to 8),
    letters("ZXCVBNM") + listOf("," to 188,"." to 190,"/" to 191),
    listOf("Ctrl" to -1,"Alt" to -4,"Shift" to -2,"空格" to 32,"←" to 37,"↑" to 38,"↓" to 40,"→" to 39,"回车" to 13),
    listOf("Esc" to 27,"Tab" to 9,"Del" to 46,"Home" to 36,"End" to 35,"PgUp" to 33,"PgDn" to 34),
    (1..11).map { "F$it" to 111+it }
)

@Composable
internal fun DesktopKeys(send: (String) -> Unit) {
    var mask by remember { mutableIntStateOf(0) }
    Column(Modifier.fillMaxWidth().heightIn(max=204.dp).verticalScroll(rememberScrollState())) {
        for (row in rows) Row(Modifier.fillMaxWidth()) {
            for ((label,code) in row) {
                val active = code < 0 && (mask and -code) != 0
                Surface(onClick={
                    if (code < 0) mask = mask xor -code
                    else { send("key:$mask:$code"); mask = 0 }
                }, modifier=Modifier.weight(1f).height(40.dp).padding(2.dp),
                    shape=RoundedCornerShape(7.dp),contentColor=Color.White,
                    color=if (active) Color(0xff275fc7) else Color(0xff263142)) {
                    Box(contentAlignment=Alignment.Center) { Text(label,fontSize=12.sp,maxLines=1) }
                }
            }
        }
    }
}
