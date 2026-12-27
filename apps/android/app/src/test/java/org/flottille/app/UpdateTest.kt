package org.flottille.app

import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.os.Build
import androidx.test.core.app.ApplicationProvider
import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.net.URL
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestCoroutineScheduler
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import org.flottille.app.FakeUpdate.Companion.APK
import org.flottille.app.FakeUpdate.Companion.CODE
import org.flottille.app.FakeUpdate.Companion.KEY
import org.flottille.app.FakeUpdate.Companion.identity
import org.flottille.app.FakeUpdate.Companion.listing
import org.flottille.app.FakeUpdate.Companion.release
import org.flottille.core.Picture
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** The app updates itself (#2384), against a played GitHub and a played Android: one test for each scenario. */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class UpdateTest {
    private val context: Context = ApplicationProvider.getApplicationContext()
    private val fake = FakeUpdate(context)

    private fun version(text: String) = AppVersion.parse(text) ?: error("$text is no version")

    private fun newest(installed: String, vararg releases: String, betas: Boolean = version(installed).channel == "beta") =
        newestOf(version(installed), betas, listing(*releases.map { release(it) }.toTypedArray()))?.version?.toString()

    private fun UpdateModel.offered() = (state as? UpdateState.Offered)?.release?.version?.toString()

    /** A model that offers `0.7.5-beta.2`, whose Update was tapped. */
    private fun updating() = fake.model().apply {
        inFront()
        // One refused before is offered again when it is asked alone.
        if (offered() == null) check()
        assertEquals("0.7.5-beta.2", offered())
        update()
    }

    @Test
    fun the_next_version_is_offered_to_a_beta_and_a_release_as_each_follows() {
        val out = arrayOf("0.7.5-beta.2", "0.7.4", "0.7.5-beta.1", "0.8.0-next.3", "0.7.4-rc.9")
        assertEquals("a beta follows the betas", "0.7.5-beta.2", newest("0.7.5-beta.1", *out))
        assertEquals("a beta follows the releases", "0.7.5", newest("0.7.5-beta.2", "0.7.5", *out))
        assertNull("a release is offered no beta", newest("0.7.4", *out))
        assertEquals("a release follows the releases", "0.7.5", newest("0.7.4", "0.7.6-beta.1", "0.7.5", *out))
        assertEquals("the tenth beta is above the ninth", "0.7.5-beta.10", newest("0.7.5-beta.2", "0.7.5-beta.9", "0.7.5-beta.10"))
        assertNull("nothing older is offered", newest("0.7.5", *out))
        // The build of a stable line or of the next version leaves for the next release.
        assertEquals("0.8.0", newest("0.8.0-next.3", "0.8.0-next.4", "0.8.1-beta.1", "0.8.0"))
        // An alpha and a build by hand are no version the app follows, installed or listed.
        for (none in listOf("0.7.5-alpha.feat-x.4", "0.0.0-local", "0.7", "0.7.5-beta")) assertNull(none, AppVersion.parse(none))
        assertNull(newest("0.7.4", "0.8.0-alpha.feat-x.4"))
        // A draft is not out.
        assertNull(newestOf(version("0.7.4"), false, listing(release("0.7.5", draft = true))))

        val beta = fake.model()
        beta.inFront()
        assertEquals("0.7.5-beta.2", beta.offered())
    }

    @Test
    fun the_channel_is_kept_past_a_release_and_is_the_user_s_to_change() {
        // A phone on the betas takes the release, and goes on with the betas.
        fake.model("0.7.5-beta.1")
        fake.listing = listing(release("0.7.6-beta.1"), release("0.7.5"))
        val released = fake.model("0.7.5").apply { inFront() }
        assertTrue(released.betas)
        assertEquals("0.7.6-beta.1", released.offered())
        // Stable: no beta any more, at once and at the next start.
        released.follow(betas = false)
        assertEquals(UpdateState.UpToDate, released.state)
        val again = fake.model("0.7.5").apply { inFront() }
        assertEquals(false to UpdateState.Quiet, again.betas to again.state)
        // And back.
        again.follow(betas = true)
        assertEquals("0.7.6-beta.1", again.offered())
    }

    @Test
    fun a_phone_on_the_releases_stays_on_them() {
        fake.listing = listing(release("0.7.6-beta.1"))
        for (first in listOf("0.7.5", "0.7.5-rc.1", "0.7.5-next.1")) {
            UpdateMemory(context).apply {
                betas = null
                next = 0
            }
            val model = fake.model(first).apply { inFront() }
            assertEquals(first, false to UpdateState.Quiet, model.betas to model.state)
        }
    }

    @Test
    fun a_debug_build_looks_for_nothing() {
        fun installed(version: String) {
            shadowOf(context.packageManager).getInternalMutablePackageInfo(context.packageName).versionName = version
        }
        val release = context.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE.inv()
        context.applicationInfo.flags = release
        installed("0.7.5-beta.1")
        assertEquals("the version a phone installs", version("0.7.5-beta.1"), updatesOf(context)?.installed)
        context.applicationInfo.flags = release or ApplicationInfo.FLAG_DEBUGGABLE
        assertNull("the same, debuggable", updatesOf(context))
        context.applicationInfo.flags = release
        installed("0.7.5-alpha.feat-x.4")
        assertNull("an alpha", updatesOf(context))
    }

    @Test
    fun a_look_that_failed_is_made_again_in_a_quarter_of_an_hour() {
        fake.listing = null
        val model = fake.model().apply { inFront() }
        assertEquals(1, fake.looks)
        fake.now += RETRY_MS - 1
        model.inFront()
        assertEquals("not at once", 1, fake.looks)
        fake.now += 1
        fake.listing = listing(release("0.7.5-beta.2"))
        model.inFront()
        assertEquals("0.7.5-beta.2", model.offered())
        fake.now += RETRY_MS
        model.inFront()
        assertEquals("then every six hours", 2, fake.looks)
    }

    @Test
    fun github_s_limit_is_said_with_when_to_look_again() {
        fake.limited = fake.now + 60 * 60 * 1000
        val clock = TestCoroutineScheduler()
        val model = fake.model(scope = CoroutineScope(UnconfinedTestDispatcher(clock))).apply {
            // Unasked, the limit is not said.
            inFront()
            assertEquals(UpdateState.Quiet, state)
            check()
        }
        assertEquals(UpdateState.Limited(fake.limited!!), model.state)
        fake.now = fake.limited!! - 1
        model.inFront()
        assertEquals(2, fake.looks)
        assertTrue(model.state is UpdateState.Limited)
        fake.now += 1
        // At the time said, with the page still open: the user can look again.
        clock.advanceTimeBy(60 * 60 * 1000L)
        clock.runCurrent()
        assertEquals(UpdateState.Quiet, model.state)
        fake.limited = null
        model.inFront()
        assertEquals("0.7.5-beta.2", model.offered())
    }

    @Test
    fun a_refused_version_is_not_offered_again_unless_it_is_asked() {
        fake.archive = null
        assertTrue(updating().state is UpdateState.Refused)
        assertEquals(UpdateState.Quiet, fake.model().apply { inFront() }.state)
        fake.now += LOOK_EVERY_MS
        assertEquals(UpdateState.Skipped(version("0.7.5-beta.2")), fake.model().apply { inFront() }.state)
        assertEquals("0.7.5-beta.2", fake.model().apply { check() }.offered())
    }

    @Test
    fun stop_ends_the_download_and_offers_the_version_again() {
        val scope = TestScope()
        val going = StandardTestDispatcher(scope.testScheduler)
        val model = fake.model(scope = CoroutineScope(UnconfinedTestDispatcher(scope.testScheduler)), io = going).apply { inFront() }
        scope.testScheduler.runCurrent()
        // It waits for its first byte.
        model.update()
        assertTrue(model.state is UpdateState.Downloading)
        // The second tap of a double one on Update falls on Stop, which has just come there.
        fake.now += STOPPABLE_MS - 1
        model.stop()
        assertTrue("a second tap on Update", model.state is UpdateState.Downloading)
        fake.now += 1
        model.stop()
        scope.testScheduler.runCurrent()
        assertEquals("0.7.5-beta.2", model.offered())
        assertEquals("nothing is left of it", emptyList<String>() to 0, fake.files to fake.prepared.size)
        // It is not skipped: another start offers it, and it can be taken again at once.
        assertEquals("0.7.5-beta.2", fake.model().apply { inFront() }.offered())
        model.update()
        scope.testScheduler.runCurrent()
        assertTrue("${model.state}", model.state is UpdateState.Installing)
        // Only a download is stopped.
        model.stop()
        assertTrue(model.state is UpdateState.Installing)
    }

    @Test
    fun a_hidden_beta_does_not_silence_a_release_below_it() {
        fake.listing = listing(release("0.7.6-beta.1"))
        val model = fake.model().apply { inFront() }
        assertEquals("0.7.6-beta.1", model.offered())
        model.skip()
        model.follow(betas = false)
        assertEquals(UpdateState.UpToDate, model.state)
        fake.now += LOOK_EVERY_MS
        fake.listing = listing(release("0.7.6-beta.1"), release("0.7.5"))
        model.inFront()
        assertEquals("0.7.5", model.offered())
    }

    @Test
    fun a_key_the_installed_one_handed_over_to_is_accepted() {
        val installed = identity(CODE)
        val other = setOf("9c1d")
        assertNull(refusal(identity(CODE + 1, signers = other).copy(history = setOf(KEY, "9c1d")), installed))
        assertEquals("a history without the installed key", Why.NotFlottilles, refusal(identity(CODE + 1, signers = other).copy(history = other), installed))
        // The other way: the old key signs nothing over the new one.
        val rotated = identity(CODE, signers = other).copy(history = setOf(KEY, "9c1d"))
        assertEquals(Why.NotFlottilles, refusal(identity(CODE + 1).copy(history = setOf(KEY)), rotated))
        // An app of several signers has none that hands over.
        assertEquals(Why.NotFlottilles, refusal(identity(CODE + 1, signers = other).copy(history = setOf(KEY)), identity(CODE, signers = setOf(KEY, "77aa"))))
    }

    @Test
    fun it_looks_as_it_comes_in_front_once_in_six_hours_and_when_asked() {
        fake.listing = listing(release("0.7.5-beta.1"))
        val model = fake.model()
        model.inFront()
        model.inFront()
        assertEquals(1, fake.looks)
        fake.now += LOOK_EVERY_MS - 1
        model.inFront()
        fake.model().inFront()
        assertEquals("another start within six hours", 1, fake.looks)
        fake.now += 1
        fake.listing = listing(release("0.7.5-beta.2"))
        model.inFront()
        assertEquals("six hours later, the app never stopped", 2, fake.looks)
        assertEquals("0.7.5-beta.2", model.offered())
        model.check()
        assertEquals("asked", 3, fake.looks)
        // A start within six hours offers what was found, its notes too, and asks nothing.
        val again = fake.model().apply { inFront() }
        assertEquals("0.7.5-beta.2", again.offered())
        assertEquals("### Remote\n\n- The phone updates itself.\n\n### Fixed\n\n- A session closes at once.", again.state.release!!.notes)
        assertEquals(3, fake.looks)
    }

    @Test
    fun an_apk_that_is_not_flottilles_is_deleted_and_never_installed() {
        val refused = mapOf(
            identity(CODE + 1, name = "org.example.other") to Why.NotFlottilles,
            identity(CODE + 1, signers = setOf("9c1d")) to Why.NotFlottilles,
            identity(CODE + 1, signers = setOf(KEY, "9c1d")) to Why.NotFlottilles,
            identity(CODE + 1, signers = emptySet()) to Why.NotFlottilles,
            null to Why.NotFlottilles,
            identity(CODE) to Why.NotNewer,
            identity(CODE - 1) to Why.NotNewer,
        )
        for ((archive, why) in refused) {
            fake.archive = archive
            val model = updating()
            assertEquals("$archive", UpdateState.Refused(model.state.release!!, why), model.state)
            assertEquals("$archive is kept", emptyList<String>(), fake.files)
        }
        fake.archive = identity(CODE + 1)

        // A file too big is not the release's.
        fake.apk = { ByteArrayInputStream(APK + 1) }
        val big = updating()
        assertEquals(UpdateState.Refused(big.state.release!!, Why.NotFlottilles), big.state)
        assertEquals(emptyList<String>(), fake.files)

        // One cut, by an error or by an end too early, can be tried again.
        for (cut in listOf({ Cutting(APK) }, { ByteArrayInputStream(APK.copyOf(APK.size / 3)) })) {
            fake.apk = cut
            val model = updating()
            assertEquals(UpdateState.Failed(model.state.release!!, Why.Cut), model.state)
            assertEquals("half a file is kept", emptyList<String>(), fake.files)
        }
        assertEquals("nothing was installed", 0, fake.installed.size)

        fake.apk = { ByteArrayInputStream(APK) }
        val whole = updating()
        assertEquals(UpdateState.Installing(whole.state.release!!), whole.state)
        assertTrue(fake.installed.single().contentEquals(APK))
        assertEquals(1f, whole.progress)
    }

    @Test
    fun a_hidden_version_stays_hidden_until_the_next() {
        val model = fake.model().apply { inFront() }
        model.skip()
        val skipped = UpdateState.Skipped(version("0.7.5-beta.2"))
        assertEquals(skipped, model.state)
        fake.now += LOOK_EVERY_MS
        model.inFront()
        assertEquals(skipped, model.state)
        assertEquals(skipped, fake.model().apply { inFront() }.state)
        // Asked, it is said again.
        assertEquals("0.7.5-beta.2", fake.model().apply { check() }.offered())

        fake.now += LOOK_EVERY_MS
        fake.listing = listing(release("0.7.5-beta.3"), release("0.7.5-beta.2"))
        assertEquals("0.7.5-beta.3", fake.model().apply { inFront() }.offered())
    }

    @Test
    fun the_request_says_nothing_of_the_user() {
        val model = updating()
        assertTrue(model.state is UpdateState.Installing)
        assertEquals(
            listOf(Published.RELEASES, "https://github.com/KristenJestin/flottille/releases/download/v0.7.5-beta.2/flottille-0.7.5-beta.2.apk", FakeUpdate.STORED),
            fake.asked,
        )
        // An address, the app's name and the type wanted: no version, no phone, no hub, no account.
        assertEquals(setOf("Flottille"), fake.headers.map { it["User-Agent"] }.toSet())
        assertEquals(setOf(setOf("User-Agent", "Accept")), fake.headers.map { it.keys }.toSet())
    }

    @Test
    fun a_redirect_is_followed_to_github_s_hosts_alone() {
        val elsewhere = listOf(
            "http://release-assets.githubusercontent.com/invented/apk",
            "https://example.org/apk",
            "https://release-assets.githubusercontent.com.example.org/apk",
            "https://release-assets.githubusercontent.com:8443/apk",
            "https://someone@release-assets.githubusercontent.com/apk",
        )
        for (address in elsewhere) {
            fake.redirect = address
            fake.asked.clear()
            val model = updating()
            assertEquals(address, UpdateState.Refused(model.state.release!!, Why.Elsewhere), model.state)
            assertEquals("https://github.com/KristenJestin/flottille/releases/tag/v0.7.5-beta.2", model.page)
            assertTrue("$address was asked", address !in fake.asked)
        }
        // For ever in circles: it stops.
        fake.redirect = "https://github.com/again"
        fake.asked.clear()
        assertTrue(updating().state is UpdateState.Failed)
        assertEquals(MAX_REDIRECTS + 1, fake.asked.count { URL(it).host == "github.com" })
        // A release that names another host, read by the next look, is no better.
        fake.now += LOOK_EVERY_MS
        fake.listing = listing(release("0.7.5-beta.2", url = "https://example.org/flottille-0.7.5-beta.2.apk"))
        fake.asked.clear()
        assertEquals(Why.Elsewhere, (updating().state as UpdateState.Refused).why)
        assertEquals(listOf(Published.RELEASES), fake.asked)

        // GitHub changes the host that serves its files: the phones follow.
        fake.listing = listing(release("0.7.5-beta.2"))
        assertTrue(Published.isGitHub("another-name.githubusercontent.com"))
        for (none in listOf("githubusercontent.com", "evilgithubusercontent.com", "github.com.example.org", "gist.github.com")) {
            assertTrue(none, !Published.isGitHub(none))
        }
    }

    @Test
    fun what_goes_wrong_is_said_in_words_and_nothing_is_left() {
        // GitHub out of reach: said when asked, never otherwise.
        fake.listing = null
        val model = fake.model()
        model.inFront()
        assertEquals(UpdateState.Quiet, model.state)
        model.check()
        assertEquals(UpdateState.Unreachable, model.state)
        fake.listing = "[" + " ".repeat(GitHub.MAX_LISTING) + "]"
        model.check()
        assertEquals("a list with no end is not read", UpdateState.Unreachable, model.state)

        // A release with no APK: the one before, when it is newer than the app, else it is said.
        fake.listing = listing(release("0.7.5-beta.3", apk = false), release("0.7.5-beta.2"))
        model.check()
        assertEquals("0.7.5-beta.2", model.offered())
        fake.listing = listing(release("0.7.5-beta.3", apk = false))
        model.check()
        assertEquals(UpdateState.NoApk(version("0.7.5-beta.3")), model.state)
        assertEquals(Published.page(version("0.7.5-beta.3")), model.page)
        fake.listing = listing(release("0.7.5-beta.1"))
        model.check()
        assertEquals(UpdateState.UpToDate, model.state)

        // A beta that was cleaned: said, and the next one offered when there is one.
        fake.listing = listing(release("0.7.5-beta.2"))
        fake.gone = true
        model.check()
        model.update()
        assertEquals(UpdateState.Refused(model.state.release!!, Why.Gone), model.state)
        model.check()
        fake.listing = listing(release("0.7.5-beta.3"))
        model.update()
        assertEquals("0.7.5-beta.3", model.offered())
        assertEquals(emptyList<String>(), fake.files)
    }

    @Test
    fun allowing_the_installs_is_explained_first_and_the_update_goes_on_after() {
        fake.allowed = false
        val model = updating()
        assertTrue(model.state is UpdateState.Permission)
        assertEquals("nothing is downloaded before", listOf(Published.RELEASES), fake.asked)
        model.inFront()
        assertTrue("back without allowing it", model.state is UpdateState.Permission)
        fake.allowed = true
        model.inFront()
        assertTrue("$model", model.state is UpdateState.Installing)
    }

    @Test
    fun an_update_asks_nothing_from_android_12_and_its_page_before() {
        val params = SessionInstaller(context).params(File(context.cacheDir, "next.apk"))
        // The one thing Android reads of it, which it gives no app.
        val asking = PackageInstaller.SessionParams::class.java.getField("requireUserAction").getInt(params)
        assertEquals(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED, asking)
        val manifest = context.packageManager.getPackageInfo(context.packageName, PackageManager.GET_PERMISSIONS)
        assertTrue("android.permission.UPDATE_PACKAGES_WITHOUT_USER_ACTION" in manifest.requestedPermissions!!)
        // Before Android 12 there is no such app: were it to come to it, its page is the one thing to handle.
        assertEquals(Build.VERSION_CODES.S, context.applicationInfo.minSdkVersion)

        // One tap on Update is all.
        val model = updating()
        assertEquals(UpdateState.Installing(model.state.release!!), model.state)
        assertEquals(1, fake.installed.size)
    }

    @Test
    fun android_that_asks_all_the_same_opens_its_page_once() {
        val model = updating()
        var opened = 0
        model.asks(fake.session) { opened++ }
        assertEquals(UpdateState.Installing(model.state.release!!, asks = true), model.state)
        assertEquals(1, opened)
        // The user leaves the page, and comes back: Continue alone opens it again.
        model.behind()
        model.inFront()
        assertEquals(1, opened)
        model.proceed()
        assertEquals(2, opened)
        // Another session's word is not this one's: given up.
        model.asks(99) { opened = 0 }
        model.outcome(99, Outcome.Installed)
        assertEquals(2, opened)
        assertEquals(listOf(99), fake.abandoned)
        assertTrue(model.state is UpdateState.Installing)

        // Asked for in the background, where Android blocks it: as the app comes back, once.
        model.outcome(fake.session, Outcome.Cancelled)
        model.behind()
        model.update()
        model.asks(fake.session) { opened++ }
        assertEquals(2, opened)
        model.inFront()
        model.behind()
        model.inFront()
        assertEquals(3, opened)

        // What was sent meanwhile is not cut by what the user answers there.
        val sent = model.uncut.hold(Until.Sent)
        model.proceed()
        assertEquals(UpdateState.Waiting(model.state.release!!, Until.Sent), model.state)
        assertEquals(3, opened)
        sent.close()
        assertEquals(4, opened)
        assertEquals(UpdateState.Installing(model.state.release!!, asks = true), model.state)
    }

    @Test
    fun an_answer_of_the_installer_before_its_number_is_matched() {
        lateinit var model: UpdateModel
        // An older session ends while the new one has no number yet: it stops nothing.
        fake.preparing = { model.outcome(17, Outcome.Cancelled) }
        // Android answers of the new one before the call that installs it returned.
        var opened = 0
        fake.committing = { id -> model.asks(id) { opened++ } }
        model = fake.model()
        model.inFront()
        model.update()
        assertEquals(UpdateState.Installing(model.state.release!!, asks = true), model.state)
        assertEquals(1, opened)
        assertEquals(emptyList<Int>(), fake.abandoned)

        model.skip()
        fake.committing = { id -> model.outcome(id, Outcome.Failed) }
        model.check()
        model.update()
        assertEquals(UpdateState.Failed(model.state.release!!, Why.NotInstalled), model.state)
    }

    @Test
    fun what_is_sent_while_android_installs_waits_for_its_end() {
        val model = updating()
        var gone = false
        val sending = CoroutineScope(Dispatchers.Unconfined).launch { model.uncut.going(Until.Sent) { gone = true } }
        assertFalse("cut by the update", gone)
        model.outcome(fake.session, Outcome.Failed)
        assertTrue("the update failed: it goes", gone && sending.isCompleted)
        // One given up as it waited holds nothing.
        model.update()
        CoroutineScope(Dispatchers.Unconfined).launch { model.uncut.going(Until.Sent) {} }.cancel()
        model.outcome(fake.session, Outcome.Failed)
        model.update()
        assertTrue(model.state is UpdateState.Installing)
    }

    @Test
    fun an_update_that_waits_can_be_given_up() {
        val model = fake.model().apply { inFront() }
        val sent = model.uncut.hold(Until.Sent)
        model.update()
        assertEquals(UpdateState.Waiting(model.state.release!!, Until.Sent), model.state)
        assertEquals("nothing goes", 0, fake.installed.size)
        model.skip()
        assertEquals(listOf(fake.session), fake.abandoned)
        assertEquals(emptyList<String>(), fake.files)
        sent.close()
        assertEquals(UpdateState.Skipped(version("0.7.5-beta.2")) to 0, model.state to fake.installed.size)
    }

    @Test
    fun not_now_gives_the_version_back_and_keeps_its_file() {
        val model = fake.model().apply { inFront() }
        val sent = model.uncut.hold(Until.Placed)
        model.update()
        assertEquals(UpdateState.Waiting(model.state.release!!, Until.Placed), model.state)
        model.later()
        assertEquals(UpdateState.Offered(model.state.release!!, downloaded = true), model.state)
        sent.close()
        assertEquals("it no longer waits", 0, fake.installed.size)
        // Not skipped, and what was downloaded is not again; a look that finds the same one changes nothing.
        fake.now += LOOK_EVERY_MS
        model.inFront()
        assertEquals(UpdateState.Offered(model.state.release!!, downloaded = true), model.state)
        val asked = fake.asked.size
        model.update()
        assertEquals(asked to 1, fake.asked.size to fake.installed.size)
        assertEquals(1, fake.prepared.size)

        // While Android's own page waits for what goes, the session it asked about is given up.
        model.asks(fake.session) {}
        val again = model.uncut.hold(Until.Sent)
        model.proceed()
        model.later()
        again.close()
        assertEquals(UpdateState.Offered(model.state.release!!), model.state)
        assertEquals(listOf(fake.session), fake.abandoned)
    }

    @Test
    fun a_newer_version_takes_the_place_of_one_downloaded() {
        val model = fake.model().apply { inFront() }
        val sent = model.uncut.hold(Until.Sent)
        model.update()
        model.later()
        sent.close()
        fake.now += LOOK_EVERY_MS
        fake.listing = listing(release("0.7.5-beta.3"))
        model.inFront()
        assertEquals("0.7.5-beta.3", model.offered())
        assertEquals(listOf(fake.session), fake.abandoned)
        assertEquals(emptyList<String>(), fake.files)
    }

    @Test
    fun an_update_that_waited_long_asks_again() {
        val model = fake.model().apply { inFront() }
        val written = model.uncut.hold(Until.Written)
        model.update()
        fake.now += THUMB_MS + 1
        written.close()
        assertEquals(UpdateState.Offered(model.state.release!!, downloaded = true), model.state)
        assertEquals("the app does not close under the thumb", 0, fake.installed.size)
        model.update()
        assertEquals(1, fake.installed.size)

        // Under the minute, it goes on by itself.
        model.outcome(fake.session, Outcome.Cancelled)
        val short = model.uncut.hold(Until.Written)
        model.update()
        fake.now += THUMB_MS
        short.close()
        assertEquals(2, fake.installed.size)
    }

    @Test
    fun a_screen_made_again_does_not_end_the_wait() {
        val clock = TestCoroutineScheduler()
        val uncut = Uncut { clock.currentTime }
        val waits = mutableListOf<Until>()
        var closed = false
        val first = uncut.hold(Until.Written)
        CoroutineScope(UnconfinedTestDispatcher(clock)).launch {
            uncut.close { waits += it }
            closed = true
        }
        // A rotation: let go, then held again by the new screen.
        first.close()
        clock.advanceTimeBy(400)
        val again = uncut.hold(Until.Written)
        clock.advanceTimeBy(5_000)
        assertFalse(closed)
        again.close()
        clock.advanceTimeBy(999)
        clock.runCurrent()
        assertFalse(closed)
        clock.advanceTimeBy(2)
        assertTrue(closed)
        assertEquals(setOf(Until.Written), waits.toSet())

        // The same when the download ends in the middle of it: nothing is held, but it just was.
        uncut.reopen()
        uncut.hold(Until.Written).close()
        closed = false
        CoroutineScope(UnconfinedTestDispatcher(clock)).launch {
            uncut.close { waits += it }
            closed = true
        }
        assertFalse(closed)
    }

    @Test
    fun shared_pictures_are_held_by_their_model() {
        val uncut = Uncut(settleMs = 0)
        val incoming = Incoming()
        val picture = Picture("image/png", ByteArray(1))
        fun closes(): Boolean {
            var closed = false
            CoroutineScope(Dispatchers.Unconfined).launch {
                uncut.close {}
                closed = true
            }.cancel()
            uncut.reopen()
            return closed
        }
        incoming.take(Pictured(listOf(picture)), uncut)
        assertFalse(closes())
        incoming.take(Pictured(emptyList()), uncut)
        assertTrue(closes())
    }

    @Test
    fun the_new_version_says_once_that_it_is_up_to_date() {
        val manager = context.getSystemService(NotificationManager::class.java)
        updating()
        assertEquals("noted before Android is told to install", listOf(version("0.7.5-beta.2")), fake.noted)
        UpToDateNotice.replaced(context, "0.7.5-beta.2")
        val said = manager.activeNotifications.single().notification
        assertEquals("Flottille is up to date", said.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("Version 0.7.5-beta.2", said.extras.getString(Notification.EXTRA_TEXT))
        assertEquals(MainActivity::class.java.name, shadowOf(said.contentIntent).savedIntent.component?.className)
        manager.cancelAll()
        // The app, opened, says it too, once.
        fake.listing = "[]"
        assertEquals(UpdateState.Updated, fake.model("0.7.5-beta.2").apply { inFront() }.state)
        assertEquals(UpdateState.Quiet, fake.model("0.7.5-beta.2").apply { inFront() }.state)
        fake.listing = listing(release("0.7.5-beta.2"))
        UpToDateNotice.replaced(context, "0.7.5-beta.2")
        assertEquals("once", 0, manager.activeNotifications.size)

        // One that failed, or another version put there by hand, is not the update's.
        updating().outcome(fake.session, Outcome.Failed)
        UpToDateNotice.replaced(context, "0.7.5-beta.2")
        updating()
        UpToDateNotice.replaced(context, "0.7.6")
        assertEquals(0, manager.activeNotifications.size)
        // Killed as it installed, and still the old version: the note goes at its next start.
        updating()
        fake.model().inFront()
        assertNull(UpdateMemory(context).replacing)
    }

    @Test
    fun what_the_installer_answers_is_said_and_the_file_goes() {
        val model = updating()
        model.outcome(fake.session, Outcome.Cancelled)
        assertEquals("0.7.5-beta.2", model.offered())
        assertEquals(emptyList<String>(), fake.files)
        model.update()
        model.outcome(fake.session, Outcome.Failed)
        assertEquals(UpdateState.Failed(model.state.release!!, Why.NotInstalled), model.state)
        model.update()
        // The cross while it installs: the session is given up.
        model.skip()
        assertEquals(listOf(fake.session), fake.abandoned)
        assertEquals(emptyList<String>(), fake.files)
    }

    @Test
    fun a_start_gives_up_what_the_last_one_left() {
        fake.folder.mkdirs()
        File(fake.folder, "1-flottille-0.7.5-beta.1.apk").writeBytes(APK)
        fake.model().inFront()
        assertEquals(emptyList<String>(), fake.files)
        assertEquals(1, fake.abandonedAll)
    }

    /**
     * An app already installed looks where it was told to on the day it was built: none of these can
     * change without leaving every phone behind, updated by hand. A repository renamed, a tag or a file
     * named otherwise, a host GitHub adds: the old ones are kept working until no phone holds them.
     */
    @Test
    fun what_an_installed_app_holds_never_changes() {
        assertEquals("https://api.github.com/repos/KristenJestin/flottille/releases?per_page=100", Published.RELEASES)
        assertEquals("v0.7.5-beta.2", Published.tag(version("0.7.5-beta.2")))
        assertEquals("flottille-0.7.5-beta.2.apk", Published.apk(version("0.7.5-beta.2")))
        for (host in listOf("api.github.com", "github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com")) {
            assertTrue(host, Published.isGitHub(host))
        }
        assertEquals("https://github.com/KristenJestin/flottille/releases", Published.PAGES)
    }

    /** [bytes], cut half way: the network went. */
    private class Cutting(private val bytes: ByteArray) : InputStream() {
        private var at = 0

        override fun read(): Int {
            if (at == bytes.size / 2) throw IOException("connection reset")
            return bytes[at++].toInt() and 0xff
        }
    }
}
