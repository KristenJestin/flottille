package org.flottille.core

import java.io.File
import java.nio.file.Files
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.flottille.core.ffi.MobileException
import org.flottille.core.ffi.Sealer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/**
 * The generated bindings, on this machine's JVM, over the core built for it: what crosses the
 * boundary (a foreign sealer, an error and its sentence, a Flow of batches, the panic kept).
 * Joining and linking are the Rust tests' (`crates/flottille-mobile/tests`).
 */
class BindingsTest {
    /** The Keystore, played. */
    private object Plain : Sealer {
        override fun seal(plain: ByteArray) = plain.map { (it.toInt() xor 0x5a).toByte() }.toByteArray()
        override fun open(sealed: ByteArray) = seal(sealed)
    }

    /** A Keystore that fails as Android's does at times: neither sealed nor refused, thrown. */
    private object Throwing : Sealer {
        override fun seal(plain: ByteArray): ByteArray = throw IllegalStateException("the Keystore is locked")
        override fun open(sealed: ByteArray): ByteArray = throw IllegalStateException("the Keystore is locked")
    }

    private fun folder(): File = Files.createTempDirectory("flottille-core").toFile()

    @Test
    fun a_core_opens_in_its_folder_and_is_no_member_before_it_joins() {
        FlottilleCore(folder(), Plain).use { core ->
            assertNull(core.fingerprint)
            assertFalse(core.joined)
            assertEquals("", core.view.role)
            assertTrue(core.view.machines.isEmpty())
        }
    }

    @Test
    fun a_code_that_is_not_a_pair_code_is_refused_with_its_sentence() = runBlocking {
        FlottilleCore(folder(), Plain).use { core ->
            try {
                core.join("not a code", "phone")
                fail("a code that is not one is refused")
            } catch (refused: MobileException.Refused) {
                assertTrue(refused.why, refused.why.isNotEmpty())
            }
        }
    }

    @Test
    fun the_batches_of_a_phone_that_joined_no_hub_say_so() = runBlocking {
        FlottilleCore(folder(), Plain).use { core ->
            try {
                core.batches().first()
                fail("no hub, no batch")
            } catch (refused: MobileException.Refused) {
                assertTrue(refused.why, refused.why.contains("joined no hub"))
            }
        }
    }

    @Test
    fun a_request_without_a_connection_is_refused() = runBlocking {
        FlottilleCore(folder(), Plain).use { core ->
            try {
                core.request("server", "project.list")
                fail("no connection, no request")
            } catch (refused: MobileException.Refused) {
                assertTrue(refused.why, refused.why.contains("not connected"))
            }
        }
    }

    @Test
    fun a_sealer_that_throws_leaves_the_phone_not_joined_and_says_why() {
        val folder = folder()
        File(folder, "device.sealed").writeBytes(ByteArray(44) { 1 })
        FlottilleCore(folder, Throwing).use { core ->
            assertFalse(core.joined)
            assertTrue(core.view.said.toString(), core.view.said.any { it.contains("the Keystore is locked") })
        }
        assertNull(FlottilleCore.lastPanic(folder))
    }

    @Test
    fun a_time_between_messages_reads_as_the_window_s() {
        val zone = java.time.ZoneId.of("Europe/Paris")
        fun at(text: String) = java.time.LocalDateTime.parse(text).atZone(zone).toInstant().toEpochMilli()
        fun said(before: String, at: String, twelve: Boolean = false) =
            FlottilleCore.timeBetween(at(before), at(at), at("2026-12-23T20:00"), zone, twelve)
        assertEquals("09:12", said("2026-12-23T08:42", "2026-12-23T09:12"))
        assertNull(said("2026-12-23T08:43", "2026-12-23T09:12"))
        assertEquals("00:02", said("2026-12-22T23:58", "2026-12-23T00:02"))
        assertEquals("Yesterday 18:40", said("2026-12-22T12:00", "2026-12-22T18:40"))
        assertEquals("Yesterday 6:40 PM", said("2026-12-22T12:00", "2026-12-22T18:40", twelve = true))
        // Before the clocks went back: each instant has its own offset.
        assertEquals("24 October 14:05", said("2026-10-24T12:00", "2026-10-24T14:05"))
        // Over a message a bot told, however close to the one before.
        fun told(at: String, twelve: Boolean = false) = FlottilleCore.timeSaid(at(at), at("2026-12-23T20:00"), zone, twelve)
        assertEquals("16:12", told("2026-12-23T16:12"))
        assertEquals("Yesterday 6:40 PM", told("2026-12-22T18:40", twelve = true))
        // The line of a usage limit, its two instants and the provider's words.
        fun limit(ended: String?, sentence: String? = null) = FlottilleCore.limitSaid(
            LimitKept(at("2026-12-23T10:42"), ended?.let { at(it) }, resumed = true, sentence = sentence), at("2026-12-23T20:00"), zone, false,
        )
        assertEquals("Usage limit reached · 10:42", limit(null))
        assertEquals("Usage limit reached · 10:42 · add funds to continue", limit(null, "add funds to continue"))
        assertEquals("Usage limit reached · 10:42 · resumed Sun 27 Dec, 13:00", limit("2026-12-27T13:00"))
    }

    @Test
    fun a_usage_limit_is_said_on_the_phone_s_clock() {
        val zone = java.time.ZoneId.of("Europe/Paris")
        fun at(text: String) = java.time.LocalDateTime.parse(text).atZone(zone).toInstant().toEpochMilli()
        // The clocks go back between the two: the reset has its own offset.
        val now = at("2026-10-22T20:00")
        val wait = """{"reset_at":${at("2026-10-27T13:00")},"resume":true,"limited_at":1,"limit":"Weekly","account":"Claude","waiting":3}"""
        assertEquals(
            LimitBarSaid(
                "Usage limit reached", "Weekly · resumes Tuesday 27 October, 13:00", LimitAct.DontResume, "Don't resume",
                waiting = "3 things wait for Ada",
            ),
            FlottilleCore.limitBarSaid("""{"wait":$wait,"ran":false}""", "Ada", now, zone, false),
        )
        assertNull(FlottilleCore.limitBarSaid("""{"ran":false}""", "", now, zone, false))
        val said = FlottilleCore.limitsSaid(listOf(LimitWaiter("a1", wait), LimitWaiter("b1", wait, "Ada")), now, zone, true)
        assertEquals("1 session and Ada resume", said.lines.single().who)
        assertEquals("Tuesday 27 October, 1:00 PM", said.lines.single().until)
        assertEquals(listOf("a1" to "", "b1" to ""), said.rows.map { it.id to it.said })
    }

    @Test
    fun a_panic_kept_is_read_once_at_the_next_start() {
        val folder = folder()
        assertNull(FlottilleCore.lastPanic(folder))
        File(folder, "panic.txt").writeText("panicked at src/mobile.rs:1:1:\nthe core broke")
        assertEquals("panicked at src/mobile.rs:1:1:\nthe core broke", FlottilleCore.lastPanic(folder))
        assertNull(FlottilleCore.lastPanic(folder))
    }
}
