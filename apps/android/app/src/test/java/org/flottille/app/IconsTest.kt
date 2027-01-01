package org.flottille.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** The app's icons are the window's (#2673): the closed list, each the very drawing of its file. */
class IconsTest {
    private val list = File("../../../crates/flottille-window/assets/icons")
    private val source = File("src/main/java/org/flottille/app/ui/Icons.kt").readText()

    /** Each icon of the app: the file it names, and the paths it draws. */
    private val drawn = source.substringAfter("}.build()").split(" = icon(").drop(1).map { icon ->
        val texts = Regex("\"([^\"]*)\"").findAll(icon.substringBefore("    val ").substringBefore("/**")).map { it.groupValues[1] }.toList()
        texts.first() to texts.drop(1)
    }

    @Test
    fun an_icon_is_one_of_the_closed_list_drawn_as_its_file_draws_it() {
        assertTrue("the icons are read: $drawn", drawn.size > 20)
        for ((name, paths) in drawn) {
            val file = File(list, "$name.svg")
            assertTrue("$name is no icon of the list", file.exists())
            val kept = Regex(" d=\"([^\"]*)\"").findAll(file.readText()).map { it.groupValues[1] }.toList()
            assertEquals(name, kept, paths)
        }
    }

    @Test
    fun a_program_s_mark_is_the_window_s_drawing() {
        val brands = File("src/main/java/org/flottille/app/ui/Brands.kt").readText()
        val marks = Regex("= mark\\(\\s*\"(\\w+)\",\\s*\"([^\"]*)\"").findAll(brands).map { it.groupValues[1] to it.groupValues[2] }.toList()
        assertEquals(listOf("claude", "codex", "opencode"), marks.map { it.first })
        for ((name, path) in marks) {
            val file = File("../../../crates/flottille-window/assets/brands/$name.svg").readText()
            assertEquals(name, Regex("\\sd=\"([^\"]*)\"").findAll(file).map { it.groupValues[1] }.toList(), listOf(path))
        }
    }

    @Test
    fun one_drawing_is_never_there_twice() {
        assertEquals(drawn.map { it.first }.distinct(), drawn.map { it.first })
    }

    @Test
    fun a_screen_draws_no_icon_of_its_own() {
        val screens = File("src/main/java").walk().filter { it.extension == "kt" && it.name !in listOf("Icons.kt", "Brands.kt") }
        val own = screens.filter { "ImageVector.Builder" in it.readText() || "addPathNodes" in it.readText() }
        assertEquals(emptyList<String>(), own.map { it.name }.toList())
    }
}
