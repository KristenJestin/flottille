package org.flottille.app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.content.pm.Signature
import android.os.Build
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.Closeable
import java.io.File
import java.io.FilterInputStream
import java.io.IOException
import java.io.InputStream
import java.net.URL
import java.security.MessageDigest
import java.util.Locale
import javax.net.ssl.HttpsURLConnection
import kotlin.coroutines.CoroutineContext
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

// The app updates itself (`docs/remote.md`, "The app's update"): it reads this repository's public
// releases on GitHub, with no account, and hands Android's installer the APK of its next version once
// the file has proved to be Flottille's. It shares nothing with the core: nothing of the hub, of a
// machine or of the pairing is in its requests.

/**
 * What an installed app holds for ever: one that looks elsewhere, or for another name, finds its next
 * version nowhere, and is updated by hand. `UpdateTest` says why each must not change, and
 * `android_apk.rs` holds what the release publishes to them.
 */
object Published {
    /** One page of the releases: a hundred holds the last betas and releases (the alphas are cleaned). */
    const val RELEASES = "https://api.github.com/repos/KristenJestin/flottille/releases?per_page=100"

    fun tag(version: AppVersion) = "v$version"

    fun apk(version: AppVersion) = "flottille-$version.apk"

    /** Every release, and one of them: where the user takes an APK by hand when the app cannot. */
    const val PAGES = "https://github.com/KristenJestin/flottille/releases"

    fun page(version: AppVersion) = "$PAGES/tag/${tag(version)}"

    /**
     * Whether [host] is GitHub's: its API, its site, and whatever serves its files, which has changed
     * its name before (`objects.`, then `release-assets.`).
     */
    fun isGitHub(host: String): Boolean =
        host.lowercase(Locale.ROOT).let { it == "api.github.com" || it == "github.com" || it.endsWith(".githubusercontent.com") }
}

/**
 * A version the app follows (`docs/releases.md`, "The version"): a release (`0.7.4`), or a pre-release
 * of a [channel] (`beta`, `rc`, `next`), its [count]. An alpha's and a build by hand's are none.
 */
data class AppVersion(val major: Int, val minor: Int, val patch: Int, val channel: String = "", val count: Int = 0) : Comparable<AppVersion> {
    val release: Boolean get() = channel.isEmpty()

    /** A pre-release is below its release, and `beta.9` below `beta.10`. */
    override fun compareTo(other: AppVersion): Int =
        compareValuesBy(this, other, AppVersion::major, AppVersion::minor, AppVersion::patch, AppVersion::release, AppVersion::count)

    override fun toString(): String = "$major.$minor.$patch" + if (release) "" else "-$channel.$count"

    companion object {
        private val SHAPE = Regex("""(\d{1,6})\.(\d{1,6})\.(\d{1,6})(?:-(beta|rc|next)\.(\d{1,6}))?""")

        fun parse(text: String): AppVersion? {
            val (major, minor, patch, channel, count) = SHAPE.matchEntire(text)?.destructured ?: return null
            return AppVersion(major.toInt(), minor.toInt(), patch.toInt(), channel, count.ifEmpty { "0" }.toInt())
        }
    }
}

/** The APK a release carries: where GitHub serves it, and its size in bytes. */
data class Apk(val url: String, val size: Long)

/** A release newer than the app, its [apk] (none while it carries none) and what is new in it ([whatsNew]). */
data class Release(val version: AppVersion, val apk: Apk?, val notes: String = "")

/**
 * The newest release of [listing] (GitHub's list, as JSON) above [installed], and beta when [betas] are
 * followed too: of those with an APK, else one that has none yet. A draft, and a tag that is no version
 * the app follows, are passed over.
 */
fun newestOf(installed: AppVersion, betas: Boolean, listing: String): Release? {
    val releases = JSONArray(listing)
    return (0 until releases.length()).mapNotNull { releases.optJSONObject(it) }
        .filterNot { it.optBoolean("draft") }
        .mapNotNull { release ->
            val tag = release.optString("tag_name")
            AppVersion.parse(tag.removePrefix("v"))
                ?.takeIf { Published.tag(it) == tag && (it.release || (betas && it.channel == "beta")) && it > installed }
                ?.let { Release(it, apkOf(release, it), whatsNew(release.optString("body"))) }
        }
        .maxWithOrNull(compareBy({ it.apk != null }, { it.version }))
}

private fun apkOf(release: JSONObject, version: AppVersion): Apk? {
    val assets = release.optJSONArray("assets") ?: return null
    return (0 until assets.length()).mapNotNull { assets.optJSONObject(it) }
        .filter { it.optString("name") == Published.apk(version) }
        .map { Apk(it.optString("browser_download_url"), it.optLong("size")) }
        .firstOrNull { it.size > 0 }
}

private val PULL_REQUEST = Regex(""" \(#\d+\)$""")

/**
 * What is new in a release, of its [body] as `tools/changelog.sh` writes it: the areas and their
 * notes, as the window's What's new says them, without the numbers of the pull requests nor the raw
 * list of subjects.
 */
fun whatsNew(body: String): String =
    body.lines()
        .dropWhile { !it.startsWith("### ") }
        .takeWhile { it.trim() != "### All changes" }
        .joinToString("\n") { it.trimEnd().replace(PULL_REQUEST, "") }
        .trim()

/** At most one look in this time, unless the user asks. */
const val LOOK_EVERY_MS = 6 * 60 * 60 * 1000L

/** An update that waited goes on by itself this long after its tap, at most: later, it asks again. */
const val THUMB_MS = 60 * 1000L

/** A download is stopped from then on. */
const val STOPPABLE_MS = 600L

/** After a look that failed, the next one: the network may be back. */
const val RETRY_MS = 15 * 60 * 1000L

// The requests.

/** What a request answered: a redirect is an answer, never followed by the [Web] itself. */
class Response(val status: Int, val body: InputStream, val header: (String) -> String? = { null }) : Closeable {
    override fun close() = body.close()
}

/** The network as the update sees it: one GET, with these [headers] and none other of ours. */
fun interface Web {
    fun get(url: URL, headers: Map<String, String>): Response
}

object HttpsWeb : Web {
    override fun get(url: URL, headers: Map<String, String>): Response {
        val connection = url.openConnection() as? HttpsURLConnection ?: throw IOException("$url is not https")
        connection.instanceFollowRedirects = false
        connection.useCaches = false
        connection.connectTimeout = 15_000
        connection.readTimeout = 30_000
        for ((name, value) in headers) connection.setRequestProperty(name, value)
        val status = connection.responseCode
        val body = (if (status in 200..299) connection.inputStream else connection.errorStream) ?: ByteArrayInputStream(ByteArray(0))
        return Response(
            status,
            object : FilterInputStream(body) {
                override fun close() = try {
                    super.close()
                } finally {
                    connection.disconnect()
                }
            },
            connection::getHeaderField,
        )
    }
}

/** Redirects followed for one request, at most. */
const val MAX_REDIRECTS = 5

private val REDIRECTS = setOf(301, 302, 303, 307, 308)

/** [url] when it is https on a host of GitHub's; refused otherwise. */
private fun onGitHub(url: URL): URL {
    val port = url.port == -1 || url.port == 443
    if (url.protocol != "https" || !Published.isGitHub(url.host) || !port || url.userInfo != null) {
        throw Elsewhere(url)
    }
    return url
}

/** A download sent to a host that is not known as GitHub's. */
class Elsewhere(url: URL) : IOException("$url is not GitHub's")

/** GitHub answers no more to this network until [until] (milliseconds since the epoch), when it says it. */
class Limited(val until: Long?) : IOException("GitHub's limit is reached")

/** A download that ended before the size its release says. */
class Cut : IOException("the download ended before its size")

/** A download larger than its release says: not the release's file. */
class Oversized : IOException("the download is larger than the release's file")

/** The release's APK is no longer there: the old betas are cleaned. */
class Gone : IOException("the release's APK is no longer there")

/** The repository's releases, as anyone reads them. */
class GitHub(private val web: Web) {
    fun newest(installed: AppVersion, betas: Boolean): Release? =
        follow(Published.RELEASES, "application/vnd.github+json").use { reply ->
            if (reply.status == 429 || (reply.status == 403 && reply.header("X-RateLimit-Remaining") == "0")) {
                throw Limited(reply.header("X-RateLimit-Reset")?.toLongOrNull()?.times(1000))
            }
            if (reply.status != 200) throw IOException("GitHub answered ${reply.status}")
            val listing = ByteArrayOutputStream()
            reply.body.chunks { bytes, count ->
                listing.write(bytes, 0, count)
                if (listing.size() > MAX_LISTING) throw IOException("the list of releases is over $MAX_LISTING bytes")
            }
            newestOf(installed, betas, listing.toString(Charsets.UTF_8.name()))
        }

    /** [apk] into [file], its [progress] from 0 to 1. One cut, or not of its size, leaves no file. */
    fun download(apk: Apk, file: File, progress: (Float) -> Unit) {
        file.parentFile?.mkdirs()
        try {
            follow(apk.url, "application/octet-stream").use { reply ->
                if (reply.status == 404) throw Gone()
                if (reply.status != 200) throw IOException("GitHub answered ${reply.status}")
                var total = 0L
                file.outputStream().use { out ->
                    reply.body.chunks { bytes, count ->
                        total += count
                        if (total > apk.size) throw Oversized()
                        out.write(bytes, 0, count)
                        progress(total.toFloat() / apk.size)
                    }
                }
                if (total != apk.size) throw Cut()
            }
        } catch (failed: Throwable) {
            file.delete()
            throw failed
        }
    }

    /** GET [address], its redirects followed by hand: each https, on GitHub's hosts, or never asked. */
    private fun follow(address: String, accept: String): Response {
        var url = onGitHub(URL(address))
        repeat(MAX_REDIRECTS + 1) {
            val reply = web.get(url, mapOf("User-Agent" to USER_AGENT, "Accept" to accept))
            if (reply.status !in REDIRECTS) return reply
            reply.close()
            url = onGitHub(URL(url, reply.header("Location") ?: throw IOException("GitHub redirected to nowhere")))
        }
        throw IOException("GitHub redirected more than $MAX_REDIRECTS times")
    }

    private fun InputStream.chunks(each: (ByteArray, Int) -> Unit) {
        val buffer = ByteArray(64 * 1024)
        while (true) {
            val read = read(buffer)
            if (read < 0) return
            each(buffer, read)
        }
    }

    companion object {
        /** GitHub wants a name; it says the app's and nothing of the phone, not even the app's version. */
        const val USER_AGENT = "Flottille"

        /** The most of the list of releases that is read: a hundred of them weigh 2 MB. */
        const val MAX_LISTING = 16 * 1024 * 1024
    }
}

// The checks of the file.

/**
 * What Android says of an app, or of an APK: its package, its version code, the certificates that sign
 * it (SHA-256), and its [history]: the certificates it was signed with before, each of which signed the
 * next, as Android verified it.
 */
data class Identity(val packageName: String, val versionCode: Long, val signers: Set<String>, val history: Set<String> = emptySet())

/** Android's package manager, as the update sees it. */
interface Packages {
    /** The installed app; null when it cannot be read. */
    fun installed(): Identity?

    /** The APK [apk]; null when it cannot be read. */
    fun archive(apk: File): Identity?

    /** Whether the user allowed the app to install apps. */
    fun canInstall(): Boolean
}


/**
 * Why [apk] must not be installed over [installed], null when it may: the same package, of a higher
 * version code, signed by exactly the same certificates, or by a key the installed one handed over to
 * (the release key can be changed so, never otherwise). What cannot be read is refused.
 */
fun refusal(apk: Identity?, installed: Identity?): Why? = when {
    apk == null || installed == null || apk.packageName != installed.packageName -> Why.NotFlottilles
    apk.signers.isEmpty() || (apk.signers != installed.signers && installed.signers.singleOrNull() !in apk.history) -> Why.NotFlottilles
    apk.versionCode <= installed.versionCode -> Why.NotNewer
    else -> null
}

class AndroidPackages(private val context: Context) : Packages {
    private val manager: PackageManager get() = context.packageManager

    override fun installed(): Identity? = runCatching {
        identity(manager.getPackageInfo(context.packageName, PackageManager.GET_SIGNING_CERTIFICATES))
    }.getOrNull()

    override fun archive(apk: File): Identity? = runCatching {
        // GET_SIGNATURES too: an older Android reads the certificates of a file only when it is asked so.
        @Suppress("DEPRECATION")
        manager.getPackageArchiveInfo(apk.path, PackageManager.GET_SIGNING_CERTIFICATES or PackageManager.GET_SIGNATURES)?.let(::identity)
    }.getOrNull()

    override fun canInstall(): Boolean = manager.canRequestPackageInstalls()

    private fun identity(info: PackageInfo): Identity? {
        val signing = info.signingInfo ?: return null
        val prints = { certificates: Array<Signature>? ->
            certificates.orEmpty().map { certificate ->
                MessageDigest.getInstance("SHA-256").digest(certificate.toByteArray()).joinToString("") { String.format(Locale.ROOT, "%02x", it) }
            }.toSet()
        }
        // An app of several signers has no history.
        val history = if (signing.hasMultipleSigners()) null else signing.signingCertificateHistory
        return Identity(info.packageName, info.longVersionCode, prints(signing.apkContentsSigners), prints(history))
    }
}

// The installation.

/** Android's installer. */
interface Installer {
    /** Writes [apk], checked, into a new session of the installer: its id. Nothing is installed yet. */
    fun prepare(apk: File): Int

    /** Installs the session [id]: from here Android may end the app at any time. */
    fun commit(id: Int)

    /** The session [id] is given up: nothing of it is installed. */
    fun abandon(id: Int)

    /** Every session the app left is given up. */
    fun abandonAll()
}

enum class Outcome { Installed, Cancelled, Failed }

/**
 * The installer's sessions; what each says reaches [InstallStatus]. Android is asked for no page of its
 * own (an app that updates itself, once allowed to install apps), and may ask the user all the same.
 */
class SessionInstaller(
    private val context: Context,
    private val asking: Int = PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED,
) : Installer {
    private val installer get() = context.packageManager.packageInstaller

    internal fun params(apk: File) = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
        setAppPackageName(context.packageName)
        setSize(apk.length())
        setRequireUserAction(asking)
    }

    override fun prepare(apk: File): Int {
        val id = installer.createSession(params(apk))
        try {
            installer.openSession(id).use { session ->
                session.openWrite("flottille.apk", 0, apk.length()).use { out ->
                    apk.inputStream().use { it.copyTo(out) }
                    session.fsync(out)
                }
            }
        } catch (failed: Exception) {
            abandon(id)
            throw failed
        }
        return id
    }

    override fun commit(id: Int) {
        // The last words written are on the disk before Android ends the app.
        Drafts(context).flush()
        val status = Intent(context, InstallStatus::class.java)
        // The installer adds what it says to the intent: it is one that can be changed.
        val told = PendingIntent.getBroadcast(context, id, status, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE)
        installer.openSession(id).use { it.commit(told.intentSender) }
    }

    override fun abandon(id: Int) {
        // One that ended is no longer there to give up.
        runCatching { installer.abandonSession(id) }
    }

    override fun abandonAll() = installer.mySessions.forEach { abandon(it.sessionId) }
}

/** What the installer says of a session: it asks the user (its page is to open), or it is over. */
class InstallStatus : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as FlottilleApplication
        val updates = app.updates ?: return
        val session = intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -1)
        when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                val page = page(intent) ?: return updates.outcome(session, Outcome.Failed)
                // From the activity in front, in the app's own task: in a task of its own, a page left
                // from an earlier installation could open twice, or keep this one from opening.
                updates.asks(session) { runCatching { app.front?.startActivity(page) } }
            }
            PackageInstaller.STATUS_SUCCESS -> updates.outcome(session, Outcome.Installed)
            PackageInstaller.STATUS_FAILURE_ABORTED -> updates.outcome(session, Outcome.Cancelled)
            else -> updates.outcome(session, Outcome.Failed)
        }
    }

    private fun page(intent: Intent): Intent? =
        if (Build.VERSION.SDK_INT >= 33) {
            intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
        } else {
            @Suppress("DEPRECATION") intent.getParcelableExtra(Intent.EXTRA_INTENT)
        }
}

// What the app keeps.

/**
 * Whether the app follows the betas, when it looks next, the release it found, the version not to
 * offer again (the user hid it, or its file was refused), and the one handed to Android's installer.
 */
class UpdateMemory(context: Context) {
    private val prefs: SharedPreferences = context.getSharedPreferences("update", Context.MODE_PRIVATE)

    var betas: Boolean?
        get() = if (prefs.contains(BETAS)) prefs.getBoolean(BETAS, false) else null
        set(value) = prefs.edit().apply { if (value == null) remove(BETAS) else putBoolean(BETAS, value) }.apply()

    /** 0 before the first look. */
    var next: Long
        get() = prefs.getLong(NEXT, 0)
        set(value) = prefs.edit().putLong(NEXT, value).apply()

    var hidden: AppVersion?
        get() = prefs.getString(HIDDEN, null)?.let(AppVersion::parse)
        set(value) = prefs.edit().putString(HIDDEN, value?.toString()).apply()

    var found: Release?
        get() {
            val version = prefs.getString(FOUND, null)?.let(AppVersion::parse) ?: return null
            return Release(version, Apk(prefs.getString(URL, null) ?: return null, prefs.getLong(SIZE, 0)), prefs.getString(NOTES, null).orEmpty())
        }
        set(value) = prefs.edit()
            .putString(FOUND, value?.version?.toString())
            .putString(URL, value?.apk?.url)
            .putLong(SIZE, value?.apk?.size ?: 0)
            .putString(NOTES, value?.notes)
            .apply()

    /** What the next version reads to say that it is in place: on the disk at once, since Android ends the app. */
    var replacing: AppVersion?
        get() = prefs.getString(REPLACING, null)?.let(AppVersion::parse)
        set(value) {
            prefs.edit().putString(REPLACING, value?.toString()).commit()
        }

    /** Whether Android has put this version in place, and the app has not said it yet. */
    var arrived: Boolean
        get() = prefs.getBoolean(ARRIVED, false)
        set(value) = prefs.edit().putBoolean(ARRIVED, value).apply()

    /** When the releases were last read; 0 before the first time. */
    var looked: Long
        get() = prefs.getLong(LOOKED, 0)
        set(value) = prefs.edit().putLong(LOOKED, value).apply()

    private companion object {
        const val LOOKED = "looked"
        const val ARRIVED = "arrived"
        const val REPLACING = "replacing"
        const val BETAS = "betas"
        const val NEXT = "next-look"
        const val HIDDEN = "hidden"
        const val FOUND = "found"
        const val URL = "found-url"
        const val SIZE = "found-size"
        const val NOTES = "found-notes"
    }
}

// The update.

/** Why an update did not go to its end. */
enum class Why {
    /** The download ended before its size. */
    Cut,

    /** Android did not install it. */
    NotInstalled,

    /** The file is not of the app, or not of its key. */
    NotFlottilles,

    /** The file's version is not above the app's. */
    NotNewer,

    /** GitHub sent the download to an address that is not known as its own. */
    Elsewhere,

    /** The release's file is no longer there. */
    Gone,
}

/**
 * Where the update is: the one value the screens read ([UpdateModel.state]). It says nothing of how it is
 * drawn, nor in which words, which are `UpdatePage.kt`'s alone.
 */
sealed interface UpdateState {
    /** The release it is about, when it is about one: its card and its line are drawn. */
    val release: Release? get() = null

    /** Update was tapped, and goes on by itself. */
    val underWay: Boolean get() = this is Downloading || this is Waiting || this is Installing

    /** The app does not know whether there is a newer version than its own. */
    data object Quiet : UpdateState

    /** The user asked: the app looks. */
    data object Looking : UpdateState

    /** The user asked, and nothing is newer. */
    data object UpToDate : UpdateState

    /** Android has just put this version in place of the one before. */
    data object Updated : UpdateState

    /** [version] is out, and the user skipped it. */
    data class Skipped(val version: AppVersion) : UpdateState

    /** The user asked, and GitHub could not be reached. */
    data object Unreachable : UpdateState

    /** The user asked, and GitHub answers no more to this network until [until] (milliseconds since the epoch). */
    data class Limited(val until: Long) : UpdateState

    /** The user asked: [version] is out, with no APK yet. */
    data class NoApk(val version: AppVersion) : UpdateState

    /** It can be taken; [downloaded], its file is on the phone already, checked. */
    data class Offered(override val release: Release, val downloaded: Boolean = false) : UpdateState

    /** Android must allow the app to install apps: said before its page opens. */
    data class Permission(override val release: Release) : UpdateState

    data class Downloading(override val release: Release) : UpdateState

    /** It did not go to its end; it can be tried again. */
    data class Failed(override val release: Release, val why: Why) : UpdateState

    /** The app can do no more for it: trying again would give the same. */
    data class Refused(override val release: Release, val why: Why) : UpdateState

    /** Downloaded and checked: it goes on by itself once [until], since installing ends the app. */
    data class Waiting(override val release: Release, val until: Until) : UpdateState

    /** Android's installer has it, and ends the app; [asks] when its page waits for the user instead. */
    data class Installing(override val release: Release, val asks: Boolean = false) : UpdateState
}


/**
 * The update of a build of [installed]: it looks as the app comes in front, at most once in
 * [LOOK_EVERY_MS] (in [RETRY_MS] after a look that failed), and when asked; then the download, the checks and the installation,
 * which waits for what is [uncut]. [folder] holds the APK, and nothing else. Every method is called on the main thread.
 */
class UpdateModel(
    val installed: AppVersion,
    private val github: GitHub,
    private val packages: Packages,
    private val installer: Installer,
    private val memory: UpdateMemory,
    private val folder: File,
    private val scope: CoroutineScope,
    private val io: CoroutineContext = Dispatchers.IO,
    val uncut: Uncut = Uncut(),
    private val now: () -> Long = System::currentTimeMillis,
) {
    var state by mutableStateOf<UpdateState>(UpdateState.Quiet)
        private set

    /** How much of the APK came, 0 to 1, while it downloads. */
    var progress by mutableFloatStateOf(0f)
        private set

    /**
     * Whether the betas are followed, or the releases alone. The first version that ran decides, and
     * the user after it: a beta's phone that takes a release goes on with the betas.
     */
    var betas by mutableStateOf(memory.betas ?: (installed.channel == "beta").also { memory.betas = it })
        private set

    /** GitHub's page of the release the card is about, else of them all. */
    val page: String get() = (state.release?.version ?: (state as? UpdateState.NoApk)?.version)?.let(Published::page) ?: Published.PAGES

    /** When the app last read the releases (milliseconds since the epoch); 0 before the first time. */
    var looked by mutableLongStateOf(memory.looked)
        private set

    /** How long ago that was, as the rows of the app say it. */
    val lookedAgo: String get() = ago(looked, now())

    /** When Update was tapped last, and when its download began. */
    private var tapped = 0L
    private var began = 0L

    private var started = false
    private var job: Job? = null

    /** The installer's session of this installation, what opens its page, and the file it was given. */
    private var session: Int? = null
    private var opens: (() -> Unit)? = null

    /** The installer's page is to open: as the app is in front, once. Android blocks it from the background. */
    private var unopened = false
    private var front = false
    private var file: File? = null

    /** Each download has a file of its own: one given up that ends late removes its own only. */
    private var attempt = 0

    /**
     * The app comes in front. The first time, what the last start left is given up. Then the app looks
     * when it is time; back from Android's page that allows it, the update goes on; and the
     * installer's page that was asked for in the background opens.
     */
    fun inFront() {
        front = true
        (state as? UpdateState.Limited)?.let(::over)
        when {
            !started -> {
                started = true
                job = scope.launch {
                    withContext(io) {
                        folder.listFiles()?.forEach { it.delete() }
                        installer.abandonAll()
                        // Another version than this one was handed over: it was not installed.
                        if (memory.replacing != installed) memory.replacing = null
                    }
                    if (memory.arrived) {
                        memory.arrived = false
                        state = UpdateState.Updated
                    }
                    offer(memory.found)
                    if (due()) look(asked = false)
                }
            }
            state is UpdateState.Permission -> if (packages.canInstall()) update()
            state is UpdateState.Installing -> open()
            job?.isActive != true && due() -> job = scope.launch { look(asked = false) }
        }
    }

    /** The app is no longer in front. */
    fun behind() {
        front = false
    }

    /** A clock put back does not stop the app from looking. */
    private fun due(): Boolean = now() >= memory.next || memory.next - now() > LOOK_EVERY_MS

    /** The user follows the betas, or the releases alone: the app looks at once. */
    fun follow(betas: Boolean) {
        if (betas == this.betas || state.underWay) return
        this.betas = betas
        memory.betas = betas
        memory.found = null
        check()
    }

    /** Offers what was found, unless the user skipped it or its file was refused. */
    private fun offer(found: Release?) {
        val newer = found?.takeIf { it.version > installed }
        (state as? UpdateState.Offered)?.takeIf { it.downloaded }?.let {
            if (it.release.version == newer?.version) return
            giveUp()
        }
        state = when {
            newer == null -> if (state == UpdateState.Updated) UpdateState.Updated else UpdateState.Quiet
            newer.version == memory.hidden -> UpdateState.Skipped(newer.version)
            else -> UpdateState.Offered(newer)
        }
    }

    /** A look that taught nothing: what was known before is known no more. */
    private fun unsure() {
        if (state == UpdateState.Updated || state == UpdateState.UpToDate) state = UpdateState.Quiet
    }

    /** GitHub's limit has passed: the user can look again. */
    private fun over(limited: UpdateState.Limited) {
        if (state == limited && now() >= limited.until) state = UpdateState.Quiet
    }

    /** "Check now": a look whatever the time, and what it found is said, a version hidden before too. */
    fun check() {
        if (state is UpdateState.Downloading) return
        job?.cancel()
        giveUp()
        state = UpdateState.Looking
        job = scope.launch { look(asked = true) }
    }

    private suspend fun look(asked: Boolean) {
        memory.next = now() + RETRY_MS
        val found = try {
            withContext(io) { github.newest(installed, betas) }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (limited: Limited) {
            memory.next = (limited.until ?: 0).coerceIn(now() + RETRY_MS, now() + LOOK_EVERY_MS)
            if (asked) {
                val told = UpdateState.Limited(memory.next)
                state = told
                scope.launch {
                    delay(told.until - now())
                    over(told)
                }
            } else {
                unsure()
            }
            return
        } catch (failed: Exception) {
            // Unasked, it is not said: what was offered before still is.
            if (asked) state = UpdateState.Unreachable else unsure()
            return
        }
        memory.next = now() + LOOK_EVERY_MS
        looked = now()
        memory.looked = looked
        memory.found = found?.takeIf { it.apk != null }
        when {
            !asked -> {
                if (found != null) unsure()
                offer(memory.found)
            }
            found == null -> state = UpdateState.UpToDate
            found.apk == null -> state = UpdateState.NoApk(found.version)
            else -> state = UpdateState.Offered(found)
        }
    }

    /** Update, or Try again: the permission, the download, the checks, then Android's installer. */
    fun update() {
        val release = state.release ?: return
        val apk = release.apk ?: return
        if (state.underWay) return
        if (!packages.canInstall()) {
            state = UpdateState.Permission(release)
            return
        }
        job?.cancel()
        tapped = now()
        // Downloaded, checked and written into a session before: it is not again.
        session?.let { id ->
            job = scope.launch { install(release, id) }
            return
        }
        progress = 0f
        began = tapped
        state = UpdateState.Downloading(release)
        val file = File(folder, "${++attempt}-${Published.apk(release.version)}")
        this.file = file
        job = scope.launch {
            try {
                withContext(io) {
                    github.download(apk, file) { done ->
                        ensureActive()
                        // A step for each percent the card says, not for each read.
                        if ((done * 100).toInt() != (progress * 100).toInt()) progress = done
                    }
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (other: Oversized) {
                refuse(release, Why.NotFlottilles)
                return@launch
            } catch (other: Elsewhere) {
                state = UpdateState.Refused(release, Why.Elsewhere)
                return@launch
            } catch (gone: Gone) {
                // An old beta that was cleaned: the next one is offered, when there is one.
                look(asked = false)
                if (state.release.let { it == null || it.version <= release.version }) refuse(release, Why.Gone)
                return@launch
            } catch (failed: Exception) {
                state = UpdateState.Failed(release, Why.Cut)
                return@launch
            }
            val why = withContext(io) { refusal(packages.archive(file), packages.installed()) }
            if (why != null) {
                refuse(release, why)
                return@launch
            }
            // Its number is known before it is committed: whatever Android answers, however soon, is
            // matched to it, and what it says of an older session stops nothing.
            val id = try {
                withContext(io) { installer.prepare(file).also { if (!isActive) installer.abandon(it) } }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failed: Exception) {
                notInstalled(release)
                return@launch
            }
            session = id
            install(release, id)
        }
    }

    /** The session [id] holds [release]: Android is told to install it, once nothing goes that it would cut. */
    private suspend fun install(release: Release, id: Int) {
        var waited = false
        uncut.close { until ->
            waited = true
            state = UpdateState.Waiting(release, until)
        }
        if (waited && now() - tapped > THUMB_MS) {
            // The tap is long gone: the app does not close under the user's thumb, it asks again.
            uncut.reopen()
            state = UpdateState.Offered(release, downloaded = true)
            return
        }
        state = UpdateState.Installing(release)
        try {
            withContext(io) {
                memory.replacing = release.version
                installer.commit(id)
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failed: Exception) {
            notInstalled(release)
        }
    }

    private suspend fun notInstalled(release: Release) {
        // Given up meanwhile: nothing to say.
        currentCoroutineContext().ensureActive()
        giveUp()
        state = UpdateState.Failed(release, Why.NotInstalled)
    }

    /** [release] is not Flottille's, or not there: said now, and not offered again unless it is asked. */
    private fun refuse(release: Release, why: Why) {
        giveUp()
        memory.hidden = release.version
        memory.found = null
        state = UpdateState.Refused(release, why)
    }

    /** The installer asks the user about the session [id] all the same, on a page that [open] opens. */
    fun asks(id: Int, open: () -> Unit) {
        val release = state.release
        if (release == null || session != id) return installer.abandon(id)
        opens = open
        state = UpdateState.Installing(release, asks = true)
        // The user's answer ends the app, not Android by itself: what they send meanwhile goes.
        uncut.reopen()
        proceed()
    }

    /** Continue: the installer's page again. */
    fun proceed() {
        unopened = opens != null
        open()
    }

    /** Opens the installer's page once, in front, when nothing goes that its answer would cut. */
    private fun open() {
        val release = state.release ?: return
        if (!unopened || !front) return
        job?.cancel()
        job = scope.launch {
            uncut.close { until -> state = UpdateState.Waiting(release, until) }
            uncut.reopen()
            state = UpdateState.Installing(release, asks = true)
            if (!front) return@launch
            unopened = false
            opens?.invoke()
        }
    }

    /** What became of the session [id]. */
    fun outcome(id: Int, outcome: Outcome) {
        val release = state.release?.takeIf { session == id } ?: return
        job?.cancel()
        session = null
        giveUp(installed = outcome == Outcome.Installed)
        state = when (outcome) {
            Outcome.Installed -> UpdateState.Quiet
            Outcome.Cancelled -> UpdateState.Offered(release)
            Outcome.Failed -> UpdateState.Failed(release, Why.NotInstalled)
        }
    }

    /**
     * Stop: the download ends, and the version is offered again. Not in its first moment: Stop comes under
     * the finger that tapped Update, whose second tap is no answer to it.
     */
    fun stop() {
        val release = (state as? UpdateState.Downloading)?.release ?: return
        if (now() - began in 0 until STOPPABLE_MS) return
        job?.cancel()
        giveUp()
        state = UpdateState.Offered(release)
    }

    /** Not now: it waits no more, and is offered again, its file kept for when it is taken. */
    fun later() {
        val release = (state as? UpdateState.Waiting)?.release ?: return
        job?.cancel()
        // A session that Android has already asked about is spent.
        val spent = opens != null
        if (spent) giveUp()
        state = UpdateState.Offered(release, downloaded = !spent)
    }

    /** Skip this version: not offered until the next one, and what was under way is given up. */
    fun skip() {
        val release = state.release ?: return
        job?.cancel()
        giveUp()
        memory.hidden = release.version
        state = UpdateState.Skipped(release.version)
    }

    /** Nothing is left half done: the installer's session is given up and the file deleted. */
    private fun giveUp(installed: Boolean = false) {
        session?.let(installer::abandon)
        session = null
        opens = null
        unopened = false
        uncut.reopen()
        // Installed, it is the next version's to read.
        if (!installed && memory.replacing != null) memory.replacing = null
        file?.delete()
        file = null
    }
}

/** The update of this app; null for a build that looks for nothing: a debug one, an alpha, one by hand. */
fun updatesOf(context: Context): UpdateModel? {
    if (context.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0) return null
    val name = context.packageManager.getPackageInfo(context.packageName, 0).versionName ?: return null
    return UpdateModel(
        AppVersion.parse(name) ?: return null,
        GitHub(HttpsWeb),
        AndroidPackages(context),
        SessionInstaller(context),
        UpdateMemory(context),
        File(context.cacheDir, "update"),
        CoroutineScope(SupervisorJob() + Dispatchers.Main),
    )
}

/**
 * One notification, once Android put this version in place of the one that handed it over: the app does
 * not open by itself, and Android says nothing of an update it asked nothing for.
 */
object UpToDateNotice {
    const val CHANNEL = "updates"
    const val ID = 8281
    const val TITLE = "Flottille is up to date"

    /** Android replaced the app, by [installed]. One replaced otherwise (by hand) says nothing. */
    fun replaced(context: Context, installed: String?) {
        val memory = UpdateMemory(context)
        val replacing = memory.replacing ?: return
        memory.replacing = null
        if (installed != replacing.toString()) return
        memory.arrived = true
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(NotificationChannel(CHANNEL, "Updates of the app", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(
            context,
            ID,
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        // Not allowed to notify, Android draws none.
        manager.notify(
            ID,
            noticeBuilder(context, CHANNEL)
                .setContentTitle(TITLE)
                .setContentText("Version $installed")
                .setContentIntent(open)
                .setAutoCancel(true)
                .build(),
        )
    }
}
