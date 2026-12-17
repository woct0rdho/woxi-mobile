package com.woctordho.woximobile

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption

class NotebookFilesTest {
    @get:Rule
    val folder = TemporaryFolder()

    private class FakePreference : NotebookPreference {
        var lastName: String? = null

        override fun getLast(): String? = lastName

        override fun setLast(name: String?) {
            lastName = name
        }
    }

    private fun writeReplacing(
        file: File,
        bytes: ByteArray,
    ): Boolean =
        AtomicNotebookFile.write(file, bytes) { temp, base ->
            try {
                Files.move(temp.toPath(), base.toPath(), StandardCopyOption.REPLACE_EXISTING)
                true
            } catch (_: Exception) {
                false
            }
        }

    private class Harness(
        val files: NotebookFiles,
        val prefs: FakePreference,
        val dir: File,
        var failWrites: Boolean = false,
    ) {
        fun file(name: String): File = File(dir, name)

        fun readText(name: String): Pair<String, Boolean>? {
            val content = files.openContent(name) ?: return null
            return content.stream.bufferedReader().use { it.readText() } to content.pending
        }
    }

    private fun create(): Harness {
        val dir = File(folder.root, "notebooks")
        val prefs = FakePreference()
        lateinit var harness: Harness
        val files =
            NotebookFiles(
                dir = dir,
                preference = prefs,
                writeFile = { f, bytes -> !harness.failWrites && writeReplacing(f, bytes) },
            )
        harness = Harness(files, prefs, dir)
        return harness
    }

    @Test
    fun singleUntouchedReservationIsReleasedOnWriteSwitchOrReload() {
        val h = create()
        h.files.beginPage("p1")
        assertEquals("Untitled.ipynb", h.files.nextName("Untitled.ipynb"))
        assertEquals("Untitled 2.ipynb", h.files.nextName("Untitled.ipynb"))

        // Writing the reserved name consumes the reservation.
        assertTrue(h.files.autosave("Untitled 2.ipynb", "{}".toByteArray(), "p1"))
        assertEquals("Untitled.ipynb", h.files.nextName("Untitled.ipynb"))

        // Switching to another notebook drops the untouched reservation.
        h.files.setCurrent("Untitled 2.ipynb", "p1")
        assertEquals("Untitled.ipynb", h.files.nextName("Untitled.ipynb"))

        // A new page drops untouched reservations as well.
        h.files.beginPage("p2")
        assertEquals("Untitled.ipynb", h.files.nextName("Untitled.ipynb"))
    }

    @Test
    fun stalePageAutosaveIsRejected() {
        val h = create()
        h.files.beginPage("p1")
        assertTrue(h.files.autosave("Alpha.ipynb", "{\"v\":1}".toByteArray(), "p1"))
        h.files.beginPage("p2")
        assertFalse(h.files.autosave("Alpha.ipynb", "{\"v\":2}".toByteArray(), "p1"))
        assertEquals("{\"v\":1}", h.file("Alpha.ipynb").readText())
    }

    @Test
    fun failedWriteStaysReadableAndVisibleInListUntilFlushSucceeds() {
        val h = create()
        h.files.beginPage("p1")
        h.files.setCurrent("Blocked.ipynb", "p1")
        h.failWrites = true
        assertFalse(h.files.autosave("Blocked.ipynb", "{\"v\":2}".toByteArray(), "p1"))
        assertEquals("{\"v\":2}" to true, h.readText("Blocked.ipynb"))
        assertEquals(listOf("Blocked.ipynb"), h.files.list().map { it.name })
        assertEquals(LastNotebook("Blocked.ipynb", pending = true), h.files.lastNotebook())

        assertFalse(h.files.autosave("Blocked.ipynb", "{\"v\":5}".toByteArray(), "p1"))
        assertEquals("{\"v\":5}" to true, h.readText("Blocked.ipynb"))

        h.failWrites = false
        h.files.flush()
        assertEquals("{\"v\":5}", h.file("Blocked.ipynb").readText())
        assertEquals("{\"v\":5}" to false, h.readText("Blocked.ipynb"))
        assertEquals(LastNotebook("Blocked.ipynb", pending = false), h.files.lastNotebook())
    }

    @Test
    fun renameHandlesSnapshotsCollisionsReservationsAndPreferences() {
        val h = create()
        h.files.beginPage("p1")
        h.files.setCurrent("Old.ipynb", "p1")
        assertTrue(h.files.autosave("Old.ipynb", "{\"old\":1}".toByteArray(), "p1"))
        assertEquals("Old.ipynb", h.prefs.lastName)

        val renamed = h.files.rename("Old.ipynb", "New.ipynb", "{\"new\":2}".toByteArray(), "p1")
        assertTrue(renamed.ok)
        assertTrue(renamed.written)
        assertFalse(h.file("Old.ipynb").exists())
        assertEquals("{\"new\":2}", h.file("New.ipynb").readText())
        assertEquals("New.ipynb", h.prefs.lastName)

        h.file("Other.ipynb").writeText("{\"other\":1}")
        val collision = h.files.rename("New.ipynb", "Other.ipynb", "{\"new\":4}".toByteArray(), "p1")
        assertFalse(collision.ok)
        assertFalse(collision.written)
        assertEquals("a notebook with that name already exists", collision.message)
        assertEquals("New.ipynb", h.prefs.lastName)

        // Cannot rename onto the currently reserved untouched name.
        val reserved = h.files.nextName("Scratch")
        assertFalse(h.files.rename("New.ipynb", reserved, null, "p1").ok)

        val stale = h.files.rename("New.ipynb", "Stale.ipynb", null, "old-page")
        assertFalse(stale.ok)
        assertFalse(h.file("Stale.ipynb").exists())
    }

    @Test
    fun failedRenameKeepsFailedSnapshotForNonCurrentNotebook() {
        val h = create()
        h.files.beginPage("p1")
        h.files.setCurrent("Dossier.ipynb", "p1")
        h.failWrites = true
        assertFalse(h.files.autosave("Dossier.ipynb", "{\"d\":1}".toByteArray(), "p1"))

        h.files.setCurrent("Visible.ipynb", "p1")
        assertFalse(h.files.rename("Dossier.ipynb", "Dossier2.ipynb", null, "p1").ok)
        assertEquals("{\"d\":1}" to true, h.readText("Dossier.ipynb"))

        h.failWrites = false
        assertTrue(h.files.rename("Dossier.ipynb", "Dossier2.ipynb", null, "p1").ok)
        assertFalse(h.file("Dossier.ipynb").exists())
        assertEquals("{\"d\":1}", h.file("Dossier2.ipynb").readText())
        assertEquals("Visible.ipynb", h.prefs.lastName)
    }

    @Test
    fun deleteRemovesFileClearsPreferenceAndRejectsStalePage() {
        val h = create()
        h.files.beginPage("p1")
        h.files.setCurrent("Gone.ipynb", "p1")
        assertTrue(h.files.autosave("Gone.ipynb", "{}".toByteArray(), "p1"))
        assertNull(h.files.delete("Gone.ipynb", "p1"))
        assertFalse(h.file("Gone.ipynb").exists())
        assertNull(h.prefs.lastName)
        assertNull(h.files.openContent("Gone.ipynb"))

        assertNull(h.files.delete("Missing.ipynb", "p1"))

        h.file("Live.ipynb").writeText("{}")
        assertEquals("stale page", h.files.delete("Live.ipynb", "old-page"))
        assertTrue(h.file("Live.ipynb").exists())
    }

    @Test
    fun firstAccessSweepsOrphanTempsAndLoadLastFallsBackToNewest() {
        val dir = File(folder.root, "notebooks")
        assertTrue(dir.mkdirs())
        val orphan = File(dir, "Orphan.ipynb" + AtomicNotebookFile.TEMP_SUFFIX).apply { writeText("partial") }
        File(dir, "Older.ipynb").apply { writeText("1"); setLastModified(1_000_000L) }
        File(dir, "Newer.ipynb").apply { writeText("2"); setLastModified(2_000_000L) }

        val h = create()
        assertEquals(listOf("Newer.ipynb", "Older.ipynb"), h.files.list().map { it.name })
        assertFalse(orphan.exists())
        h.prefs.lastName = "Older.ipynb"
        assertEquals(LastNotebook("Older.ipynb", false), h.files.lastNotebook())
        h.prefs.lastName = "Missing.ipynb"
        assertEquals(LastNotebook("Newer.ipynb", false), h.files.lastNotebook())
    }
}
