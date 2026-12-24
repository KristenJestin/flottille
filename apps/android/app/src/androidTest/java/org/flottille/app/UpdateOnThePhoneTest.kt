package org.flottille.app

import android.accessibilityservice.AccessibilityService
import android.app.Activity
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageInstaller
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.ByteArrayInputStream
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/** The app's update against a real Android: what it reads of a file, its installer, and what an update keeps. */
@RunWith(AndroidJUnit4::class)
class UpdateOnThePhoneTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val application = instrumentation.targetContext.applicationContext as FlottilleApplication
    private val installer get() = application.packageManager.packageInstaller

    private fun until(what: String, holds: () -> Boolean) {
        val limit = System.currentTimeMillis() + 30_000
        while (!holds()) {
            check(System.currentTimeMillis() < limit) { "$what within 30 s" }
            Thread.sleep(100)
        }
    }

    @Test
    fun android_says_whose_a_file_is() {
        val packages = AndroidPackages(application)
        val installed = packages.installed()!!
        assertEquals("org.flottille.app", installed.packageName)
        assertTrue("$installed", installed.signers.single().matches(Regex("[0-9a-f]{64}")))
        assertEquals("the app's own APK, as a file", installed, packages.archive(File(application.packageCodePath)))
        val tests = packages.archive(File(instrumentation.context.packageCodePath))
        assertEquals("org.flottille.app.test", tests?.packageName)
        assertEquals(Why.NotFlottilles, refusal(tests, installed))
        val junk = File(application.cacheDir, "junk.apk").apply { writeText("no APK") }
        assertNull(packages.archive(junk))
        assertNull("a debug build looks for nothing", updatesOf(application))
    }

    /**
     * The app's own APK, signed by `ci.sh` with another key, and with one its key handed over to: what
     * Android reads of each, not what a test says of it.
     */
    @Test
    fun an_apk_of_another_key_is_refused_and_one_of_a_key_handed_over_to_is_not() {
        val arguments = InstrumentationRegistry.getArguments()
        val packages = AndroidPackages(application)
        val installed = packages.installed()!!
        val (foreign, rotated) = listOf("foreign", "rotated").map { name ->
            val path = arguments.getString(name)
            // Skipped by hand, never on CI: what it proves is proved nowhere else.
            assumeTrue("ci.sh signs it", path != null || arguments.getString("ci") != null)
            // A version above the installed one's: the key alone decides.
            packages.archive(File(checkNotNull(path) { "ci.sh gave no $name APK" }))!!.let { it.copy(versionCode = it.versionCode + 1) }
        }
        assertEquals(installed.packageName, foreign.packageName)
        assertEquals(Why.NotFlottilles, refusal(foreign, installed))
        assertTrue("$rotated", rotated.signers != installed.signers)
        assertNull("$rotated over $installed", refusal(rotated, installed))
    }

    /** The update of an app of 0.7.4 to 0.7.5, whose file is [apk]: GitHub is played, Android is not. */
    private fun offering(apk: File, packages: Packages, installer: Installer, folder: File): UpdateModel {
        val page = "https://github.com/KristenJestin/flottille/releases/download/v0.7.5/flottille-0.7.5.apk"
        val listing = JSONArray().put(
            JSONObject().put("tag_name", "v0.7.5").put(
                "assets",
                JSONArray().put(JSONObject().put("name", "flottille-0.7.5.apk").put("size", apk.length()).put("browser_download_url", page)),
            ),
        )
        return UpdateModel(
            AppVersion(0, 7, 4),
            GitHub { url, _ ->
                Response(200, if (url.toString() == page) apk.inputStream() else ByteArrayInputStream(listing.toString().toByteArray()))
            },
            packages,
            installer,
            UpdateMemory(application),
            folder,
            CoroutineScope(Dispatchers.Main),
        ).also { application.updates = it }
    }

    /** The app in front, then Check now (a version hidden before is offered too) and Update. */
    private fun update(model: UpdateModel): Activity {
        // Its action is said: a monitor of the installer's page takes an intent that has none for one.
        val app = Intent(Intent.ACTION_MAIN).setClass(application, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val activity = instrumentation.startActivitySync(app)
        instrumentation.runOnMainSync(model::check)
        until("the release offered") { model.state is UpdateState.Offered }
        instrumentation.runOnMainSync(model::update)
        return activity
    }

    /** The app's own APK handed to an Android that asks: its page opens, and its answer comes back to the update. */
    @Test
    fun android_that_asks_all_the_same_opens_its_page_once() {
        val real = AndroidPackages(application)
        val packages = object : Packages by real {
            override fun archive(apk: File) = real.archive(apk)?.let { it.copy(versionCode = it.versionCode + 1) }

            override fun canInstall() = true
        }
        val folder = File(application.cacheDir, "update-test")
        val asking = SessionInstaller(application, PackageInstaller.SessionParams.USER_ACTION_REQUIRED)
        val model = offering(File(application.packageCodePath), packages, asking, folder)
        val pages = instrumentation.addMonitor(IntentFilter("android.content.pm.action.CONFIRM_INSTALL"), null, false)
        var activity: Activity? = null
        try {
            activity = update(model)
            until("the installer's page") { pages.hits > 0 }
            assertTrue("${model.state}", (model.state as UpdateState.Installing).asks)
            until("the page in front of the app") { application.front == null }
            assertEquals(1, pages.hits)
            assertEquals(1, installer.mySessions.size)
            instrumentation.runOnMainSync(model::skip)
            until("the session given up") { installer.mySessions.isEmpty() }
            assertEquals(emptyList<String>(), folder.list()!!.toList())
        } finally {
            instrumentation.removeMonitor(pages)
            instrumentation.runOnMainSync { activity?.finish() }
            application.updates = null
            // The installer's page is not left over the next test.
            instrumentation.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
            application.getSharedPreferences("update", 0).edit().clear().commit()
        }
    }

    /**
     * Run three times by `ci.sh`: `before` pairs this phone with a real hub and leaves a message not sent
     * and a setting; `itself` updates the app from within, which ends it (nobody is there to answer a
     * page); `after` finds what was left again, and the hub takes the phone, whose role it changed since.
     */
    @Test
    fun the_pairing_and_what_waits_survive_an_update() {
        val arguments = InstrumentationRegistry.getArguments()
        val stage = arguments.getString("update")
        assumeTrue("ci.sh runs it, around an update", stage != null)
        val phone = application.phone
        val session = SessionKey("server", "a1")
        val sound = NotifySound.of("zen-mention")!!
        val later = SessionKey("server", "a2")
        val code = application.packageManager.getPackageInfo(application.packageName, 0).longVersionCode
        if (stage == "itself") {
            val model = offering(File(arguments.getString("next")!!), AndroidPackages(application), SessionInstaller(application), File(application.cacheDir, "update"))
            // Written last, and by nothing else on the disk before the app is ended.
            Drafts(application)[Drafts.message(later)] = "and its note"
            update(model)
            until("the app ended by its update") { false }
        } else if (stage == "before") {
            assertFalse(phone.view.joined)
            assertEquals(1, code)
            runBlocking { phone.join(arguments.getString("code")!!, "pixel", "controller") }
            assertEquals("controller", phone.view.role)
            Drafts(application)[Drafts.message(session)] = "and the tests"
            ChannelSounds(application) {}.choose(sound)
            UpdateMemory(application).hidden = AppVersion(0, 7, 5)
            // Written behind the caller: on the disk before the app is ended.
            for (kept in listOf("drafts", ChannelSounds.PREFS, "update")) application.getSharedPreferences(kept, 0).edit().commit()
        } else {
            assertEquals("the app was updated", 2, code)
            assertTrue("the phone is paired still", phone.view.joined)
            assertEquals("pixel", phone.view.name)
            assertEquals("and the tests", Drafts(application)[Drafts.message(session)])
            assertEquals("and its note", Drafts(application)[Drafts.message(later)])
            assertNull("said once", UpdateMemory(application).replacing)
            assertEquals(sound, ChannelSounds(application) {}.chosen)
            assertEquals(AppVersion(0, 7, 5), UpdateMemory(application).hidden)
            // The device key opens still: the hub takes the phone and tells it what it missed.
            runBlocking { withTimeout(30_000) { phone.views().first { it.role == "viewer" } } }
        }
    }
}
