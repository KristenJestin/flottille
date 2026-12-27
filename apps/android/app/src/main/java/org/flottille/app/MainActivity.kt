package org.flottille.app

import android.Manifest
import android.app.Activity
import android.app.Application
import android.content.Intent
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.Network
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.flottille.core.FlottilleCore
import org.flottille.core.Phone
import org.flottille.core.RealPhone

/** Holds the phone's core for the life of the process: one core, whichever activity is on screen. */
class FlottilleApplication : Application() {
    private val made = lazy<Phone> { RealPhone(FlottilleCore(this)) }
    private val real: Phone by made
    private var played: Phone? = null

    /** What the runners told, drawn once each for the life of the process; a test starts its own. */
    lateinit var notices: Notices

    private val ownUpdates: UpdateModel? by lazy { updatesOf(this) }
    private var playedUpdates: UpdateModel? = null

    /** The app's own update; none for a build that looks for nothing. A test plays it, as it does the core. */
    var updates: UpdateModel?
        get() = playedUpdates ?: ownUpdates
        set(value) {
            playedUpdates = value
        }

    /** The activity in front, which opens the installer's page. */
    var front: Activity? = null

    /** The core. A test that plays it (a fake core and a fake server) sets this before the screens start. */
    var phone: Phone
        get() = played ?: real
        set(value) {
            played = value
        }

    override fun onCreate() {
        super.onCreate()
        notices = Notices(this)
        // A panic of the core is written where the next start can read it.
        FlottilleCore.keepPanics(FlottilleCore.folder(this))
        // A hub the core dials again is dialled at once on a new network, not at the end of its wait.
        getSystemService(ConnectivityManager::class.java)?.registerDefaultNetworkCallback(
            object : ConnectivityManager.NetworkCallback() {
                // A core not made yet dials nothing: it is not made for this.
                override fun onAvailable(network: Network) {
                    val core = played ?: if (made.isInitialized()) real else null
                    core?.networkChanged()
                }
            },
        )
    }
}

/** The pictures shared to the app, waiting for the session they go to. */
class Incoming : ViewModel() {
    var shared by mutableStateOf(Pictured(emptyList()))
        private set
    private var hold: AutoCloseable? = null

    /** [shared] waits for its session, and an update of the app waits for it: [uncut]. */
    fun take(shared: Pictured, uncut: Uncut?) {
        val last = hold
        hold = if (shared.pictures.isEmpty()) null else uncut?.hold(Until.Placed)
        last?.close()
        this.shared = shared
    }

    override fun onCleared() {
        hold?.close()
    }
}

class MainActivity : ComponentActivity() {
    // Registered before the activity starts: the gallery, and the camera with its permission.
    private val pictures = SystemPictures(this)
    private val tunnels = SystemTunnelHost(this)
    private val background = SystemBackground(this)
    private val sounds by lazy { ChannelSounds(this) }

    // Asked once the phone joined: without it, Android shows none of the notifications. Whatever the
    // answer, Settings says it and leads to the system's page.
    private val notifying = registerForActivityResult(ActivityResultContracts.RequestPermission()) {}
    private var askedNotifying = false

    // What an intent asks of the app: a session to open (a notification's, #828), pictures to place
    // (the share sheet). Both wait here until the screens take them.
    private var open by mutableStateOf<SessionKey?>(null)
    // Held by a model, which a rotation keeps: the share is read once, so the activity must not
    // lose what it read.
    private val incoming: Incoming by viewModels()
    private val viewer: PictureViewer by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        pictures.clearLeftovers()
        val phone = (application as FlottilleApplication).phone
        // A recreated activity (a rotation) holds the same intent: what it shared is not read again.
        taken(intent, recreated = savedInstanceState != null)
        // A paired phone keeps its connection to the hub in a service, from its join on.
        askedNotifying = savedInstanceState != null
        lifecycleScope.launch {
            lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
                while (!phone.view.joined) delay(JOINED_CHECK)
                keepReachable()
            }
        }
        setContent {
            FlottilleApp(
                phone = phone,
                deviceName = Build.MODEL.orEmpty().ifBlank { "phone" },
                pictures = pictures,
                shared = incoming.shared.pictures,
                sharedNote = incoming.shared.refused,
                onSharedPlaced = { incoming.take(Pictured(emptyList()), uncut) },
                open = open,
                // Taken: the same session's next notification opens it again.
                onOpened = { open = null },
                tunnels = tunnels,
                background = background,
                sounds = sounds,
                updates = (application as FlottilleApplication).updates,
                viewer = viewer,
            )
        }
    }

    override fun onResume() {
        super.onResume()
        val app = application as FlottilleApplication
        app.front = this
        app.updates?.inFront()
    }

    override fun onPause() {
        super.onPause()
        val app = application as FlottilleApplication
        // Another one may be in front already.
        if (app.front === this) {
            app.front = null
            app.updates?.behind()
        }
    }

    override fun onDestroy() {
        // Left for good with the camera open: its picture comes to nobody.
        if (isFinishing) uncut?.picked()
        super.onDestroy()
    }

    private val uncut: Uncut? get() = (application as FlottilleApplication).updates?.uncut

    private fun keepReachable() {
        HubService.start(this)
        if (!askedNotifying && Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            askedNotifying = true
            notifying.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        taken(intent, recreated = false)
    }

    private fun taken(intent: Intent, recreated: Boolean) {
        val asked = asked(intent, packageName, recreated)
        asked.open?.let { open = it }
        if (asked.share) {
            // Read off the main thread: a picture can be megabytes. Nothing is sent: the pictures
            // wait for the user to say which session they go to.
            lifecycleScope.launch {
                incoming.take(withContext(Dispatchers.IO) { readPictures(sharedUris(intent), ResolverReader(contentResolver)) }, uncut)
            }
        }
    }

    companion object {
        /** An intent that opens a session's page names its machine and its agent. */
        const val EXTRA_MACHINE = "org.flottille.app.MACHINE"
        const val EXTRA_AGENT = "org.flottille.app.AGENT"
        private const val JOINED_CHECK = 2_000L
    }
}
