package org.flottille.app

import android.content.pm.PackageManager
import android.graphics.drawable.AdaptiveIconDrawable
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The app wears Flottille's icon (#1242): its own resources, not Android's default. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class AppIconTest {
    private val context: android.content.Context = ApplicationProvider.getApplicationContext()
    private val application = context.packageManager.getApplicationInfo(context.packageName, PackageManager.GET_META_DATA)

    private fun entry(id: Int): String = context.resources.getResourceName(id)

    @Test
    fun the_application_icon_is_the_app_s_own_resource() {
        assertNotEquals("the manifest names no android:icon: Android's default shows", 0, application.icon)
        assertEquals("org.flottille.app:mipmap/ic_launcher", entry(application.icon))
    }

    @Test
    fun the_round_icon_is_the_app_s_own_resource() {
        val id = context.resources.getIdentifier("ic_launcher_round", "mipmap", context.packageName)
        assertNotEquals("no mipmap/ic_launcher_round", 0, id)
        // The merged manifest is not read back by Robolectric's PackageManager for roundIcon: the
        // source manifest is the place the attribute is set.
        val manifest = java.io.File("src/main/AndroidManifest.xml").readText()
        assertTrue(manifest, manifest.contains("android:roundIcon=\"@mipmap/ic_launcher_round\""))
    }

    @Test
    fun the_launcher_icon_is_adaptive_with_a_themed_layer() {
        // Robolectric's PackageManager hands no icon back: the resource the manifest names is loaded.
        val icon = context.getDrawable(application.icon)!!
        assertTrue("an adaptive icon, got ${icon::class.java.name}", icon is AdaptiveIconDrawable)
        icon as AdaptiveIconDrawable
        assertNotNull("the mark in the foreground", icon.foreground)
        assertNotNull("the brand colour behind it", icon.background)
        assertNotNull("a monochrome layer for themed icons", icon.monochrome)
    }

    @Test
    fun the_themed_icon_and_the_notification_are_the_boat_alone_without_the_sea() {
        for (name in listOf("ic_launcher_monochrome", "ic_notification")) {
            val drawn = java.io.File("src/main/res/drawable/$name.xml").readText()
            assertEquals(name, 3, "<path".toRegex().findAll(drawn).count())
            assertTrue(name, "icon_sea" !in drawn)
        }
        assertTrue("icon_sea" in java.io.File("src/main/res/drawable/ic_launcher_foreground.xml").readText())
    }

    @Test
    fun the_notification_s_small_icon_is_the_app_s_own_drawable() {
        val id = context.resources.getIdentifier("ic_notification", "drawable", context.packageName)
        assertNotEquals("no drawable/ic_notification: the system's stands in", 0, id)
        assertNotNull(context.getDrawable(id))
    }

    @Test
    fun every_notification_wears_the_boat_on_its_own_orange() {
        val notice = noticeBuilder(context, "any").build()
        assertEquals("org.flottille.app:drawable/ic_notification", entry(notice.smallIcon.resId))
        assertEquals(0xFFFF7D4A.toInt(), notice.color)
        // And none is built another way: an icon of Android's would come back with it.
        val sources = java.io.File("src/main/java").walk().filter { it.extension == "kt" }.associate { it.name to it.readText() }
        assertEquals(emptySet<String>(), sources.filterValues { "android.R." in it }.keys)
        assertEquals(mapOf("HubService.kt" to 1), sources.mapValues { Regex("""[ (]Notification(Compat)?\.Builder\(""").findAll(it.value).count() }.filterValues { it > 0 })
        assertEquals(setOf("HubService.kt"), sources.filterValues { "setSmallIcon" in it }.keys)
    }
}
