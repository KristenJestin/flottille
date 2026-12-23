package org.flottille.app

import android.graphics.Rect as AndroidRect
import android.view.ActionMode
import android.view.Menu
import android.view.MenuItem
import android.view.View
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.ClipboardManager
import androidx.compose.ui.platform.TextToolbar
import androidx.compose.ui.platform.TextToolbarStatus
import androidx.compose.ui.text.AnnotatedString

/** What the menu of a selection in a message says: the system's own words, and the window's Quote. */
const val COPY = "Copy"
const val QUOTE = "Quote"
const val SELECT_ALL = "Select all"

/** What a message a bot told offers of the work that led to it, folded above it: the window's words. */
const val SEE_ITS_WORK = "See its work"
const val HIDE_ITS_WORK = "Hide its work"

/** One entry of a selection's menu: its words and what a tap does. */
class MenuEntry(val title: String, val action: () -> Unit)

/**
 * Shows a selection's menu over [rect] (in [view]'s coordinates) and gives back how to hide it;
 * [onHidden] is told once it is gone, whoever hid it. On a phone the system's floating toolbar.
 */
fun interface MenuPresenter {
    fun show(view: View, rect: Rect, entries: List<MenuEntry>, onHidden: () -> Unit): () -> Unit
}

/** The presenter of selection menus: the system's floating toolbar, a recorder in the tests. */
val LocalMenuPresenter = staticCompositionLocalOf<MenuPresenter> { FloatingMenu }

/** The system's floating toolbar, as a text field's own, with the entries it is given. */
object FloatingMenu : MenuPresenter {
    override fun show(view: View, rect: Rect, entries: List<MenuEntry>, onHidden: () -> Unit): () -> Unit {
        val mode = view.startActionMode(
            object : ActionMode.Callback2() {
                override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
                    entries.forEachIndexed { index, entry ->
                        menu.add(Menu.NONE, index, index, entry.title).setShowAsAction(MenuItem.SHOW_AS_ACTION_ALWAYS)
                    }
                    return true
                }

                override fun onPrepareActionMode(mode: ActionMode, menu: Menu) = false

                override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
                    entries.getOrNull(item.itemId)?.action?.invoke()
                    mode.finish()
                    return true
                }

                override fun onDestroyActionMode(mode: ActionMode) = onHidden()

                override fun onGetContentRect(mode: ActionMode, view: View, outRect: AndroidRect) {
                    outRect.set(rect.left.toInt(), rect.top.toInt(), rect.right.toInt(), rect.bottom.toInt())
                }
            },
            ActionMode.TYPE_FLOATING,
        )
        return { mode?.finish() }
    }
}

/**
 * The toolbar of a message's selection: Copy, Quote when the page has a composer, what the message
 * itself offers ([offered]), Select all.
 * Quote takes the selection as Copy would, through [clipboard], which hands it to [onQuote]
 * instead of the system's clipboard: the passage is what the user selected, as it is drawn.
 */
internal class SelectionToolbar(
    private val view: View,
    private val presenter: MenuPresenter,
    private val clipboard: QuotingClipboard,
    private val onCopied: () -> Unit,
    private val onQuote: ((String) -> Unit)?,
    private val offered: () -> MenuEntry?,
) : TextToolbar {
    private var hideShown: (() -> Unit)? = null

    override var status: TextToolbarStatus = TextToolbarStatus.Hidden
        private set

    override fun showMenu(
        rect: Rect,
        onCopyRequested: (() -> Unit)?,
        onPasteRequested: (() -> Unit)?,
        onCutRequested: (() -> Unit)?,
        onSelectAllRequested: (() -> Unit)?,
    ) {
        hideShown?.invoke()
        val entries = buildList {
            if (onCopyRequested != null) {
                add(MenuEntry(COPY) {
                    onCopyRequested()
                    onCopied()
                })
                if (onQuote != null) add(MenuEntry(QUOTE) { clipboard.taking(onQuote) { onCopyRequested() } })
            }
            offered()?.let(::add)
            if (onSelectAllRequested != null) add(MenuEntry(SELECT_ALL, onSelectAllRequested))
        }
        status = TextToolbarStatus.Shown
        var hide: (() -> Unit)? = null
        hide = presenter.show(view, rect, entries) {
            if (hideShown === hide) {
                hideShown = null
                status = TextToolbarStatus.Hidden
            }
        }
        hideShown = hide
    }

    override fun hide() {
        val shown = hideShown
        hideShown = null
        status = TextToolbarStatus.Hidden
        shown?.invoke()
    }
}

/** The clipboard a message's selection copies to: the system's, unless a Quote takes the copy. */
internal class QuotingClipboard(private val system: ClipboardManager) : ClipboardManager by system {
    private var taker: ((String) -> Unit)? = null

    /** Runs [copy], whose text goes to [take] and not to the system's clipboard. */
    fun taking(take: (String) -> Unit, copy: () -> Unit) {
        taker = take
        try {
            copy()
        } finally {
            taker = null
        }
    }

    override fun setText(annotatedString: AnnotatedString) {
        val take = taker
        if (take != null) take(annotatedString.text) else system.setText(annotatedString)
    }
}
