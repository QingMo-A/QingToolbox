package com.qingtoolbox.android

import java.time.ZonedDateTime
import org.junit.Assert.assertEquals
import org.junit.Test

class HeyboxTest {
    private val title = "签到 (连续7天以上奖励翻倍)"

    @Test fun confirmedStreakReplacesTheButton() {
        assertEquals(SignAction.DONE, signAction(title, "", false, "已连续签到", "268天"))
        assertEquals(SignAction.DONE, signAction(title, "", true, "已连续签到", "1 天"))
        assertEquals(SignAction.WAIT, signAction(title, "点击签到", false, "已连续签到", "268天"))
        assertEquals(SignAction.WAIT, signAction(title, "", true, "已连续签到", "0天"))
        assertEquals(SignAction.WAIT, signAction("我要补签", "", true, "已连续签到", "268天"))
        assertEquals(SignAction.WAIT, signAction(title, "", true, "已连续签到", ""))
    }

    @Test fun staleTasksMustBeReopenedBeforeChecking() {
        fun step(fresh: Boolean = false, clicked: Boolean = false, task: Boolean = false,
                 mine: Boolean = false, entry: Boolean = false, back: Boolean = false) =
            boxStep(fresh, clicked, task, task, task, mine, entry, false, back, true)
        assertEquals(BoxStep.BACK, step(task = true, back = true))
        assertEquals(BoxStep.BACK, step(back = true))
        assertEquals(BoxStep.PROFILE, step(mine = true))
        assertEquals(BoxStep.TASKS, step(mine = true, entry = true))
        assertEquals(BoxStep.CHECK, step(fresh = true, task = true))
        assertEquals(BoxStep.WAIT, step(clicked = true, back = true))
        assertEquals(BoxStep.WAIT, step())
    }

    @Test fun onlyDailyRowIsActionable() {
        assertEquals(SignAction.CLICK, signAction(title, "点击签到", false))
        for (other in listOf("我要补签", "签到提醒", "分享任意帖子到社交平台", "每日任务")) {
            assertEquals(SignAction.WAIT, signAction(other, "点击签到", false))
        }
        assertEquals(SignAction.WAIT, signAction(title, "去完成", false))
    }

    @Test fun clickIsNotProofOfSuccess() {
        assertEquals(SignAction.WAIT, signAction(title, "点击签到", true))
        assertEquals(SignAction.WAIT, signAction(title, "已连续签到", true))
        assertEquals(SignAction.DONE, signAction(title, "已签到", true))
    }

    @Test fun scheduleUsesLocalDaysAndCatchesUpOnce() {
        val morning = ZonedDateTime.parse("2026-12-31T08:00:00+08:00")
        assertEquals(morning.plusHours(1), nextBoxTime(morning, 540, false))
        assertEquals(morning.plusSeconds(10), nextBoxTime(morning, 420, false))
        assertEquals(morning.plusDays(1).minusHours(1), nextBoxTime(morning, 420, true))
    }
}
