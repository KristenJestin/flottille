package org.flottille.app

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.net.URL
import org.flottille.app.FakeUpdate.Companion.APK
import org.flottille.app.FakeUpdate.Companion.CODE
import org.flottille.app.FakeUpdate.Companion.KEY
import org.flottille.app.FakeUpdate.Companion.identity
import org.flottille.app.FakeUpdate.Companion.listing
import org.flottille.app.FakeUpdate.Companion.release
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The app updates itself (#2384), against a played GitHub and a played Android: one test for each scenario. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class UpdateTest {
    private val context: Context = ApplicationProvider.getApplicationContext()
    private val fake = FakeUpdate(context)

    private fun version(text: String) = AppVersion.parse(text) ?: error("$text is no version")

    private fun newest(installed: String, vararg releases: String) =
        newestOf(version(installed), listing(*releases.map { release(it) }.toTypedArray()))?.version?.toString()

    private fun UpdateModel.offered() = (state as? UpdateState.Offered)?.release?.version?.toString()

    /** A model that offers `0.7.5-beta.2`, whose Update was tapped. */
    private fun updating() = fake.model().apply {
        inFront()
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
        assertNull(newestOf(version("0.7.4"), listing(release("0.7.5", draft = true))))

        val beta = fake.model()
        beta.inFront()
        assertEquals("0.7.5-beta.2", beta.offered())
    }

    @Test
    fun a_debug_build_looks_for_nothing() {
        context.applicationInfo.flags = context.applicationInfo.flags or android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE
        assertNull(updatesOf(context))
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
            identity(CODE + 1, name = "org.example.other") to NOT_FLOTTILLE,
            identity(CODE + 1, signers = setOf("9c1d")) to NOT_FLOTTILLE,
            identity(CODE + 1, signers = setOf(KEY, "9c1d")) to NOT_FLOTTILLE,
            identity(CODE + 1, signers = emptySet()) to NOT_FLOTTILLE,
            null to NOT_FLOTTILLE,
            identity(CODE) to NOT_NEWER,
            identity(CODE - 1) to NOT_NEWER,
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
        assertEquals(UpdateState.Refused(big.state.release!!, NOT_FLOTTILLE), big.state)
        assertEquals(emptyList<String>(), fake.files)

        // One cut, by an error or by an end too early, can be tried again.
        for (cut in listOf({ Cutting(APK) }, { ByteArrayInputStream(APK.copyOf(APK.size / 3)) })) {
            fake.apk = cut
            val model = updating()
            assertEquals(UpdateState.Failed(model.state.release!!, DOWNLOAD_CUT), model.state)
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
        model.hide()
        assertEquals(UpdateState.Quiet, model.state)
        fake.now += LOOK_EVERY_MS
        model.inFront()
        assertEquals(UpdateState.Quiet, model.state)
        assertEquals(UpdateState.Quiet, fake.model().apply { inFront() }.state)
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
            assertEquals(address, UpdateState.Failed(model.state.release!!, DOWNLOAD_CUT), model.state)
            assertTrue("$address was asked", address !in fake.asked)
        }
        // For ever in circles: it stops.
        fake.redirect = "https://github.com/again"
        fake.asked.clear()
        assertTrue(updating().state is UpdateState.Failed)
        assertEquals(MAX_REDIRECTS + 1, fake.asked.count { URL(it).host == "github.com" })
        // A release whose APK is served elsewhere has none.
        assertNull(newestOf(version("0.7.4"), listing(release("0.7.5", url = "https://example.org/flottille-0.7.5.apk")))!!.apk)
    }

    @Test
    fun what_goes_wrong_is_said_in_words_and_nothing_is_left() {
        // GitHub out of reach: said when asked, never otherwise.
        fake.listing = null
        val model = fake.model()
        model.inFront()
        assertEquals(UpdateState.Quiet, model.state)
        model.check()
        assertEquals(UpdateState.NotFound(UNREACHABLE), model.state)
        fake.listing = "[" + " ".repeat(GitHub.MAX_LISTING) + "]"
        model.check()
        assertEquals("a list with no end is not read", UpdateState.NotFound(UNREACHABLE), model.state)

        // A release with no APK: the one before, when it is newer than the app, else it is said.
        fake.listing = listing(release("0.7.5-beta.3", apk = false), release("0.7.5-beta.2"))
        model.check()
        assertEquals("0.7.5-beta.2", model.offered())
        fake.listing = listing(release("0.7.5-beta.3", apk = false))
        model.check()
        assertEquals(UpdateState.NotFound("Flottille 0.7.5-beta.3 is out, but not yet for phones."), model.state)
        fake.listing = listing(release("0.7.5-beta.1"))
        model.check()
        assertEquals(UpdateState.UpToDate, model.state)

        // A beta that was cleaned: said, and the next one offered when there is one.
        fake.listing = listing(release("0.7.5-beta.2"))
        fake.gone = true
        model.check()
        model.update()
        assertEquals(UpdateState.Refused(model.state.release!!, GONE), model.state)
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
    fun the_installer_s_page_opens_again_as_the_app_comes_back() {
        val model = updating()
        var opened = 0
        model.asks(fake.session) { opened++ }
        assertEquals(UpdateState.Installing(model.state.release!!, asks = true), model.state)
        model.inFront()
        assertEquals("blocked in the background, or left", 2, opened)
        model.proceed()
        assertEquals(3, opened)
        // Another session's word is not this one's: given up.
        model.asks(99) { opened = 0 }
        model.outcome(99, Outcome.Installed)
        assertEquals(3, opened)
        assertEquals(listOf(99), fake.abandoned)
        assertTrue(model.state is UpdateState.Installing)
    }

    @Test
    fun what_the_installer_answers_is_said_and_the_file_goes() {
        val model = updating()
        model.outcome(fake.session, Outcome.Cancelled)
        assertEquals("0.7.5-beta.2", model.offered())
        assertEquals(emptyList<String>(), fake.files)
        model.update()
        model.outcome(fake.session, Outcome.Failed)
        assertEquals(UpdateState.Failed(model.state.release!!, NOT_INSTALLED), model.state)
        model.update()
        // The cross while it installs: the session is given up.
        model.hide()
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
        assertEquals(
            setOf("api.github.com", "github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com"),
            Published.HOSTS,
        )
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
