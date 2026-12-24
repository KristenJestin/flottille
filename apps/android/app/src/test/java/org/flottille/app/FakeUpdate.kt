package org.flottille.app

import android.content.Context
import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import kotlin.coroutines.CoroutineContext
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.json.JSONArray
import org.json.JSONObject

/**
 * An update played whole: a GitHub of invented releases (the tests never reach the real one), a
 * package manager and an installer. Everything runs at once, on the caller's thread.
 */
class FakeUpdate(private val context: Context) {
    /** GitHub's list of releases; null: it cannot be reached. */
    var listing: String? = listing(release("0.7.5-beta.2"))

    /** The bytes GitHub serves for the APK, and where it sends the download. */
    var apk: () -> InputStream = { ByteArrayInputStream(APK) }
    var redirect = STORED

    /** Whether the APK was cleaned from GitHub. */
    var gone = false

    /** GitHub answers no more to this network, until this time. */
    var limited: Long? = null
    val asked = mutableListOf<String>()
    val headers = mutableListOf<Map<String, String>>()
    val looks get() = asked.count { it == Published.RELEASES }

    /** What Android reads of the file downloaded, and whether the user allowed the app to install. */
    var archive: Identity? = identity(CODE + 1)
    var allowed = true

    /** What was written into a session, then what was installed, and the version noted for the next one by then. */
    val prepared = mutableListOf<ByteArray>()
    val installed = mutableListOf<ByteArray>()
    val noted = mutableListOf<AppVersion?>()

    /** What the installer says while it takes the file, before its session has a number, and as it is told to install. */
    var preparing: () -> Unit = {}
    var committing: (Int) -> Unit = {}
    val abandoned = mutableListOf<Int>()
    var abandonedAll = 0
    val session get() = 40 + prepared.size
    var now = 1_800_000_000_000L
    val folder = File(context.cacheDir, "update")
    val files get() = folder.list().orEmpty().toList()

    private val web = Web { url, said ->
        asked += url.toString()
        headers += said
        when {
            url.toString() == Published.RELEASES && limited != null -> {
                val headers = mapOf("X-RateLimit-Remaining" to "0", "X-RateLimit-Reset" to "${limited!! / 1000}")
                Response(403, ByteArrayInputStream(ByteArray(0)), headers::get)
            }
            url.toString() == Published.RELEASES -> answer(200, listing ?: throw IOException("no network"))
            url.host == "github.com" -> Response(302, ByteArrayInputStream(ByteArray(0)), mapOf("Location" to redirect)::get)
            url.toString() == STORED && !gone -> Response(200, apk())
            else -> answer(404, "")
        }
    }

    private fun answer(status: Int, body: String) = Response(status, ByteArrayInputStream(body.toByteArray()))

    /** A start of the app at [version]: what it kept of the last one is there still. */
    fun model(
        version: String = INSTALLED,
        scope: CoroutineScope = CoroutineScope(Dispatchers.Unconfined),
        io: CoroutineContext = Dispatchers.Unconfined,
    ) = UpdateModel(
        AppVersion.parse(version)!!,
        GitHub(web),
        object : Packages {
            override fun installed() = identity(CODE)

            override fun archive(apk: File) = archive

            override fun canInstall() = allowed
        },
        object : Installer {
            override fun prepare(apk: File): Int {
                preparing()
                prepared += apk.readBytes()
                return session
            }

            override fun commit(id: Int) {
                installed += prepared[id - 41]
                noted += UpdateMemory(context).replacing
                committing(id)
            }

            override fun abandon(id: Int) {
                abandoned += id
            }

            override fun abandonAll() {
                abandonedAll++
            }
        },
        UpdateMemory(context),
        folder,
        scope,
        io,
        // What is let go is so at once: `a_screen_made_again_does_not_end_the_wait` is what waits.
        Uncut(settleMs = 0),
    ) { now }

    companion object {
        const val INSTALLED = "0.7.5-beta.1"
        const val CODE = 7_053_001L
        const val KEY = "0f3a"
        const val STORED = "https://release-assets.githubusercontent.com/invented/apk"
        val APK = ByteArray(300_000) { (it % 251).toByte() }
        const val NOTES = "Flottille, built from 0123.\n\n### Remote\n\n- The phone updates itself. (#12)\n\n### Fixed\n\n" +
            "- A session closes at once. (#13)\n\n### All changes\n\n#### Features\n\n- **android**: update from within (#12)\n"

        fun identity(code: Long, name: String = "org.flottille.app", signers: Set<String> = setOf(KEY)) = Identity(name, code, signers)

        /** A release as GitHub lists it: its APK (or an archive for computers only) at [url]. */
        fun release(version: String, apk: Boolean = true, draft: Boolean = false, url: String? = null, size: Int = APK.size): JSONObject {
            val name = if (apk) "flottille-$version.apk" else "flottille-$version-x86_64-linux.tar.gz"
            val asset = JSONObject()
                .put("name", name)
                .put("size", size)
                .put("browser_download_url", url ?: "https://github.com/KristenJestin/flottille/releases/download/v$version/$name")
            return JSONObject().put("tag_name", "v$version").put("draft", draft).put("body", NOTES).put("assets", JSONArray().put(asset))
        }

        fun listing(vararg releases: JSONObject) = JSONArray(releases.toList()).toString()
    }
}
