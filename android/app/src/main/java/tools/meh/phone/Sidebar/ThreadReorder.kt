package tools.meh.phone

import android.view.HapticFeedbackConstants
import android.view.View
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.drawOutline
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import org.json.JSONObject

private val scrollEdge = 56.dp
private val scrollSpeed = 720.dp
private val lineHeight = 2.dp
private val aboveFinger = 32.dp

internal data class DropPosition(val group: String, val before: String?, val hasPlaces: Boolean)

internal class ThreadRowPosition(
    val id: String,
    val row: JSONObject,
    val thread: String,
    val group: String,
    val below: String?,
    val isFirst: Boolean = false,
    val isLast: Boolean = below == null
) {
    val isExpanded = row.bool("artifacts_expanded")
}

internal fun headerPosition(section: JSONObject): ThreadRowPosition {
    val below = section.rows("rows").firstOrNull()?.str("thread")
    return ThreadRowPosition("head:" + section.str("id"), section, "", section.str("group"), below, isFirst = true)
}

internal fun rowPositions(section: JSONObject): List<ThreadRowPosition> {
    val rows = section.rows("rows")
    return rows.mapIndexed { at, row ->
        val below = rows.getOrNull(at + 1)?.str("thread")
        val isLast = below == null && !row.bool("artifacts_expanded")
        ThreadRowPosition(row.str("id"), row, row.str("thread"), section.str("group"), below, isLast = isLast)
    }
}

internal fun artifactsPosition(of: ThreadRowPosition) =
    ThreadRowPosition("artifacts:" + of.id, of.row, "", of.group, of.below)

internal fun dropPlaces(section: JSONObject) = listOf(headerPosition(section)) + rowPositions(section).flatMap {
    if (it.isExpanded) listOf(it, artifactsPosition(it)) else listOf(it)
}

internal class ThreadReorderState(private val view: View) {
    var openMenu by mutableStateOf<String?>(null)
    var dragged by mutableStateOf<ThreadRowPosition?>(null)
        private set
    var dropPosition by mutableStateOf<DropPosition?>(null)
        private set
    var pointer by mutableStateOf(Offset.Zero)
        private set
    var list: LayoutCoordinates? = null
    val rows = mutableMapOf<String, LayoutCoordinates>()
    private var positions = emptyList<ThreadRowPosition>()
    private var hasReordered = false
    private var held: ThreadRowPosition? = null
    private var heldAt = Offset.Zero

    fun shows(next: List<ThreadRowPosition>, scroll: LazyListState) {
        if (hasReordered && next.map { it.id } != positions.map { it.id }) {
            hasReordered = false
            scroll.requestScrollToItem(scroll.firstVisibleItemIndex, scroll.firstVisibleItemScrollOffset)
        }
        positions = next
    }

    fun moveByOne(gateway: Gateway, thread: String, action: String) {
        hasReordered = true
        gateway.act(thread, action)
    }

    fun presses(at: Offset) {
        reset()
        pointer = at
    }

    fun holds(row: ThreadRowPosition) {
        openMenu = row.id
        held = row
        heldAt = pointer
    }

    fun moves(at: Offset, slop: Float): Boolean {
        pointer = at
        val row = held ?: return false
        if (dragged == null) {
            if ((at - heldAt).getDistance() < slop) return false
            openMenu = null
            dragged = row
        }
        aim()
        return true
    }

    fun aim() {
        val next = dragged?.let(::dropPositionOf)
        if (next == dropPosition) return
        dropPosition = next
        if (next != null) view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
    }

    fun drops(gateway: Gateway) {
        val thread = dragged?.thread ?: return
        val position = dropPosition ?: return
        hasReordered = true
        gateway.act(thread, "drop", "group" to position.group, "before" to position.before)
    }

    fun reset() {
        held = null
        dragged = null
        dropPosition = null
    }

    fun edgeScroll(edge: Float): Float {
        val height = list?.takeIf { it.isAttached }?.size?.height ?: return 0f
        val beyond = if (pointer.y < edge) pointer.y - edge else (pointer.y - height + edge).coerceAtLeast(0f)
        return (beyond / edge).coerceIn(-1f, 1f)
    }

    private fun boundsOf(id: String): Rect? {
        val list = list?.takeIf { it.isAttached } ?: return null
        val row = rows[id]?.takeIf { it.isAttached } ?: return null
        return list.localBoundingBoxOf(row, clipBounds = false)
    }

    private fun dropPositionOf(dragged: ThreadRowPosition): DropPosition? {
        val size = list?.takeIf { it.isAttached }?.size ?: return null
        if (pointer.x < 0 || pointer.x > size.width || pointer.y < 0 || pointer.y > size.height) return null
        for (row in positions) {
            val bounds = boundsOf(row.id) ?: continue
            if (pointer.y < bounds.top || pointer.y >= bounds.bottom) continue
            val listed = positions.firstOrNull { it.thread == dragged.thread } ?: return null
            val target = listed.row.rows("drop_targets").firstOrNull { it.str("group") == row.group } ?: return null
            if (!target.bool("has_places")) return DropPosition(row.group, null, false)
            val before = if (row.thread.isEmpty() || pointer.y > bounds.center.y) row.below else row.thread
            return DropPosition(row.group, before, true).takeIf { before.orEmpty() !in target.strings("unchanged") }
        }
        return null
    }
}

internal fun Modifier.reordersThreads(reorder: ThreadReorderState, gateway: Gateway) =
    onGloballyPositioned { reorder.list = it }.pointerInput(reorder, gateway) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            reorder.presses(down.position)
            try {
                while (true) {
                    val changes = awaitPointerEvent(PointerEventPass.Initial).changes
                    val finger = changes.firstOrNull { it.id == down.id } ?: break
                    if (!finger.pressed) {
                        if (!finger.isConsumed) reorder.drops(gateway)
                        break
                    }
                    if (reorder.moves(finger.position, viewConfiguration.touchSlop)) finger.consume()
                }
            } finally {
                reorder.reset()
            }
        }
    }

internal fun Modifier.takesDrops(reorder: ThreadReorderState, row: ThreadRowPosition, look: Look) =
    onGloballyPositioned { reorder.rows[row.id] = it }.drawWithContent {
        val position = reorder.dropPosition?.takeIf { it.group == row.group }
        if (position?.hasPlaces == false) {
            val top = if (row.isFirst) Rounded.control else 0.dp
            val bottom = if (row.isLast) Rounded.control else 0.dp
            val shape = RoundedCornerShape(top, top, bottom, bottom)
            drawOutline(shape.createOutline(size, layoutDirection, this), look.pick)
        }
        drawContent()
        if (position?.hasPlaces != true) return@drawWithContent
        val line = lineHeight.toPx()
        val y = when {
            position.before != null -> if (position.before == row.thread) 0f else return@drawWithContent
            row.isLast -> size.height - line
            else -> return@drawWithContent
        }
        drawRoundRect(look.text, Offset(0f, y), size.copy(height = line), CornerRadius(line / 2))
    }

internal fun Modifier.floatsAboveFinger(reorder: ThreadReorderState) =
    graphicsLayer { translationY = reorder.pointer.y - aboveFinger.toPx() - size.height }

@Composable
internal fun FollowsReordering(reorder: ThreadReorderState, list: LazyListState) {
    val isDragging = reorder.dragged != null
    val density = LocalDensity.current
    LaunchedEffect(isDragging) {
        if (!isDragging) return@LaunchedEffect
        val (edge, speed) = with(density) { scrollEdge.toPx() to scrollSpeed.toPx() }
        var last = withFrameNanos { it }
        while (true) {
            val now = withFrameNanos { it }
            val by = reorder.edgeScroll(edge) * speed * (now - last) / 1_000_000_000f
            last = now
            reorder.aim()
            if (by != 0f) list.scrollBy(by)
        }
    }
}
