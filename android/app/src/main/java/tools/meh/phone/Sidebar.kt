package tools.meh.phone

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject

private object Edge {
    val icon = 7.dp
    val face = 18.dp
    val markGap = 8.dp
    val words = 33.dp
}

@OptIn(ExperimentalFoundationApi::class, ExperimentalMaterial3Api::class)
@Composable
fun Sidebar(
    gateway: Gateway,
    acts: Acts,
    trail: Trail,
    showsPages: Boolean = false,
    showPages: () -> Unit = {},
    hide: (() -> Unit)? = null
) {
    val look = LocalLook.current
    val focus = LocalFocusManager.current
    val device = deviceKind()
    var looking by remember { mutableStateOf(gateway.shot == "jump") }
    var showsReachability by remember { mutableStateOf(gateway.shot == "reachability") }
    var query by remember { mutableStateOf(if (looking) gateway.typed.orEmpty() else "") }
    val typed = query.trim()
    val groups = gateway.found?.takeIf { it.str("typed") == typed }?.rows("groups").orEmpty()
    val pages = gateway.state.rows("pages")
    val threadSections = gateway.state.rows("sections")
    val listState = rememberLazyListState()
    var refreshing by remember { mutableStateOf(false) }
    val fieldGround = if (look.isDark) look.raise else look.ink
    val barHeight = TalkSize.besideOthers.height
    val requester = remember { FocusRequester() }
    val view = LocalView.current
    val reorder = remember(view) { ThreadReorderState(view) }
    val canReorder = gateway.state.bool("can_reorder_threads")

    val visibleFoundWorking by remember(groups) {
        derivedStateOf {
            val visibleKeys = listState.layoutInfo.visibleItemsInfo.mapNotNull { it.key as? String }.toSet()
            val ordered = mutableListOf<String>()
            for (group in groups) {
                val name = group.str("name")
                group.rows("found").forEachIndexed { idx, row ->
                    val key = "found:$name:$idx"
                    if (row.isNull("icon") && row.str("state") == "working" && row.bool("working") &&
                        visibleKeys.contains(key) && !ordered.contains(key)
                    ) {
                        ordered.add(key)
                    }
                }
            }
            ordered
        }
    }

    fun stop() {
        focus.clearFocus()
        looking = false
        query = ""
    }
    fun go(place: Place) {
        stop()
        gateway.ask("chose", "thread" to (place as? Place.Thread)?.id)
        trail.go(place)
    }
    fun found(row: JSONObject) {
        val place = row.obj("place") ?: return
        if (place.bool("new_space")) {
            stop()
            gateway.openSpaceForm()
            return
        }
        if (place.has("project") && !place.has("page")) {
            gateway.lastProject = place.str("project")
            gateway.ask("compose", "project" to place.str("project"))
        }
        Place.found(place)?.let(::go)
    }
    LaunchedEffect(typed, gateway.standing) {
        if (typed.isBlank()) gateway.found = null
        else {
            delay(120)
            gateway.ask("jump", "typed" to typed)
        }
    }
    BackHandler(looking) { stop() }
    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().height(Size.bar.grown).padding(start = Edge.icon),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Icon(if (gateway.hasConnectionBox) Icons.mehAsleep else Icons.meh, Edge.face, look.text)
            Spacer(Modifier.width(Edge.words - Edge.icon - Edge.face))
            Text("meh", Modifier.semantics { heading() }, color = look.text, style = Type.name)
            Box(Modifier.weight(1f).padding(start = 10.dp)) {
                gateway.syncNote?.takeIf { it.isUpdating }?.let { SyncNoteLabel(it) }
            }
            Row(Modifier.offset(x = 7.dp), verticalAlignment = Alignment.CenterVertically) {
                if (gateway.hasPages) {
                    val unread = gateway.state.str("unpinned_pages_unread")
                    val pagesLabel = when (unread) {
                        "bad", "warn" -> "Pages, needs you"
                        "" -> "Pages"
                        else -> "Pages, new"
                    }
                    val onUnpinnedPage = (trail.place as? Place.Page)?.of?.let {
                        gateway.pageFor(it)?.bool("pinned") == false
                    } == true
                    IconButton(
                        icon = "layout-grid",
                        name = pagesLabel,
                        isOn = showsPages || onUnpinnedPage,
                        unreadTone = unread,
                        cutout = look.rail
                    ) {
                        stop()
                        showPages()
                    }
                }
                IconButton(Icons.settings, "Settings", trail.place is Place.Settings) { go(Place.Settings()) }
                if (hide != null) IconButton("panel-left", "Hide the sidebar", action = hide)
            }
        }
        if (gateway.hasConnectionBox) {
            ConnectionBox(gateway, device) { showsReachability = true }
            Spacer(Modifier.height(4.dp))
        }
        SideEffect { reorder.shows(threadSections.flatMap(::dropPlaces), listState) }
        FollowsReordering(reorder, listState)
        PullToRefreshBox(
            isRefreshing = refreshing,
            onRefresh = {
                refreshing = true
                gateway.scope.launch {
                    try {
                        gateway.refresh()
                    } finally {
                        refreshing = false
                    }
                }
            },
            modifier = Modifier.fillMaxWidth().weight(1f).zIndex(1f)
        ) {
            LazyColumn(
                Modifier.fillMaxSize().then(if (canReorder) Modifier.reordersThreads(reorder, gateway) else Modifier),
                state = listState,
                contentPadding = PaddingValues(bottom = Edge.icon)
            ) {
                if (typed.isEmpty()) {
                    val pinnedArtifacts = gateway.state.rows("pinned_artifacts")
                    if (pages.isNotEmpty() || pinnedArtifacts.isNotEmpty()) {
                        item(key = "pages-top") { Spacer(Modifier.height(4.dp)) }
                        items(pages, key = { "page:" + it.str("id") }) { page ->
                            val target = page.obj("place")?.let(Place::found)
                            PageRow(gateway, page, target != null && trail.place == target) {
                                target?.let(::go)
                            }
                        }
                        items(pinnedArtifacts, key = { "artifact:" + it.str("id") }) { item ->
                            val id = item.str("id")
                            val name = item.str("name").ifEmpty { "Artifact" }
                            val icon = item.str("icon").ifEmpty { "layout-grid" }
                            val target = Place.Artifact(id, name)
                            val active = (trail.place as? Place.Artifact)?.id == id
                            var menuOpen by remember(id) { mutableStateOf(false) }
                            Row(
                                Modifier
                                    .fillMaxWidth()
                                    .heightIn(min = Size.thread.grown)
                                    .padding(top = Size.betweenThreads)
                                    .pick(active, look, Rounded.control)
                                    .press { go(target) }
                                    .padding(start = Edge.icon, end = 4.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(10.dp)
                            ) {
                                Box(Modifier.size(Size.projectTile), contentAlignment = Alignment.Center) {
                                    Icon(icon, Size.markColumn, if (active) look.text else look.quiet)
                                }
                                Text(
                                    name,
                                    Modifier.weight(1f),
                                    color = if (active) look.text else look.thread,
                                    style = Type.threadTitle,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                                Box {
                                    IconButton("ellipsis", "More for $name") { menuOpen = true }
                                    DropdownMenu(
                                        expanded = menuOpen,
                                        onDismissRequest = { menuOpen = false }
                                    ) {
                                        DropdownMenuItem(
                                            text = { Text("Open", style = Type.control, color = look.text) },
                                            onClick = {
                                                menuOpen = false
                                                go(target)
                                            }
                                        )
                                        DropdownMenuItem(
                                            text = { Text("Unpin from sidebar", style = Type.control, color = look.text) },
                                            onClick = {
                                                menuOpen = false
                                                gateway.artifact.pin(id, false)
                                            }
                                        )
                                        DropdownMenuItem(
                                            text = { Text("Archive", style = Type.control, color = look.text) },
                                            onClick = {
                                                menuOpen = false
                                                gateway.ask("archive_artifact", "artifact" to id)
                                            }
                                        )
                                    }
                                }
                            }
                        }
                    }
                    val selectedThread = (trail.place as? Place.Thread)?.id?.let {
                        gateway.info(it)?.str("top")?.ifEmpty { it } ?: it
                    }
                    threadSections.forEachIndexed { index, section ->
                        val sid = section.str("id")
                        val group = section.str("group")
                        if (index > 0 || pages.isNotEmpty() || pinnedArtifacts.isNotEmpty()) {
                            item(key = "gap:$sid") { Spacer(Modifier.height(Size.aboveSection)) }
                        }
                        item(key = "head:$sid") {
                            val folded = section.bool("folded")
                            val header = headerPosition(section)
                            val takesDrops = Modifier.takesDrops(reorder, header, look)
                            DisposableEffect(header.id) { onDispose { reorder.rows.remove(header.id) } }
                            SectionToggle(section.str("name"), folded, section.obj("hides"), takesDrops) {
                                if (group == "other") gateway.chooseOtherThreadsOpen(folded)
                                else gateway.foldSection(group, !folded)
                            }
                        }
                        items(rowPositions(section), key = { it.id }) { position ->
                            val (row, thread) = position.row to position.thread
                            val place = Place.Thread(thread)
                            val isRowOpen = selectedThread == thread
                            val spaceId = row.str("space_id")
                            val rowArtifacts = row.rows("artifacts")
                            val totalArtifacts = row.optInt("total_artifacts", rowArtifacts.size)
                            val hasArtifacts = group == "spaces" && totalArtifacts > 0
                            val isExpanded = position.isExpanded
                            DisposableEffect(position.id) { onDispose { reorder.rows.remove(position.id) } }
                            Column(Modifier.fillMaxWidth()) {
                                Row(
                                    Modifier.fillMaxWidth().takesDrops(reorder, position, look),
                                    verticalAlignment = Alignment.CenterVertically
                                ) {
                                    Box(Modifier.weight(1f)) {
                                        ThreadRow(
                                            gateway, acts, reorder, position, isRowOpen
                                        ) { go(place) }
                                    }
                                    if (hasArtifacts && spaceId.isNotEmpty()) {
                                        IconButton(
                                            if (isExpanded) "chevron-down" else "chevron-right",
                                            "${if (isExpanded) "Collapse" else "Expand"} ${row.str("title")} artifacts"
                                        ) {
                                            gateway.ask("toggle_space_artifacts", "space" to spaceId)
                                        }
                                    }
                                }
                                if (isExpanded) {
                                    val artifacts = artifactsPosition(position)
                                    DisposableEffect(artifacts.id) { onDispose { reorder.rows.remove(artifacts.id) } }
                                    Column(
                                        Modifier
                                            .fillMaxWidth()
                                            .takesDrops(reorder, artifacts, look)
                                            .padding(start = 17.dp, top = 2.dp, bottom = 2.dp)
                                            .drawBehind {
                                                drawLine(
                                                    color = look.line,
                                                    start = androidx.compose.ui.geometry.Offset(0f, 0f),
                                                    end = androidx.compose.ui.geometry.Offset(0f, size.height),
                                                    strokeWidth = 1.dp.toPx()
                                                )
                                            }
                                            .padding(start = 10.dp),
                                        verticalArrangement = Arrangement.spacedBy(1.dp)
                                    ) {
                                        for (art in rowArtifacts) {
                                            val artId = art.str("id")
                                            val artName = art.str("name").ifEmpty { "Artifact" }
                                            val artIcon = art.str("icon").ifEmpty { "layout-grid" }
                                            val hasErrors = art.bool("has_errors")
                                            val isArtOpen = (trail.place as? Place.Artifact)?.id == artId
                                            var artMenuOpen by remember(artId) { mutableStateOf(false) }
                                            Row(
                                                Modifier
                                                    .fillMaxWidth()
                                                    .heightIn(min = 44.dp)
                                                    .pick(isArtOpen, look, Rounded.control)
                                                    .press { go(Place.Artifact(artId, artName)) }
                                                    .padding(start = 8.dp, end = 2.dp),
                                                verticalAlignment = Alignment.CenterVertically,
                                                horizontalArrangement = Arrangement.spacedBy(8.dp)
                                            ) {
                                                Icon(artIcon, size = 14.dp, color = if (isArtOpen) look.text else look.quiet)
                                                Text(
                                                    artName,
                                                    Modifier.weight(1f),
                                                    style = Type.control,
                                                    color = if (isArtOpen) look.text else look.quiet,
                                                    maxLines = 1,
                                                    overflow = TextOverflow.Ellipsis
                                                )
                                                if (hasErrors) {
                                                    Box(Modifier.size(6.dp).clip(CircleShape).background(look.failed))
                                                }
                                                Box {
                                                    IconButton("ellipsis", "More for $artName") { artMenuOpen = true }
                                                    val artPinned = art.bool("pinned")
                                                    val artCanPin = artPinned || art.bool("can_pin")
                                                    DropdownMenu(
                                                        expanded = artMenuOpen,
                                                        onDismissRequest = { artMenuOpen = false }
                                                    ) {
                                                        DropdownMenuItem(
                                                            text = { Text("Open", style = Type.control, color = look.text) },
                                                            onClick = {
                                                                artMenuOpen = false
                                                                go(Place.Artifact(artId, artName))
                                                            }
                                                        )
                                                        if (artCanPin) {
                                                            DropdownMenuItem(
                                                                text = {
                                                                    Text(
                                                                        if (artPinned) "Unpin from sidebar" else "Pin to sidebar",
                                                                        style = Type.control,
                                                                        color = look.text
                                                                    )
                                                                },
                                                                onClick = {
                                                                    artMenuOpen = false
                                                                    gateway.artifact.pin(artId, !artPinned)
                                                                }
                                                            )
                                                        }
                                                        DropdownMenuItem(
                                                            text = { Text("Archive", style = Type.control, color = look.text) },
                                                            onClick = {
                                                                artMenuOpen = false
                                                                gateway.ask("archive_artifact", "artifact" to artId)
                                                            }
                                                        )
                                                    }
                                                }
                                            }
                                        }
                                        val extra = (totalArtifacts - rowArtifacts.size).coerceAtLeast(0)
                                        if (extra > 0) {
                                            Row(
                                                Modifier
                                                    .fillMaxWidth()
                                                    .heightIn(min = 44.dp)
                                                    .press {
                                                        go(place)
                                                        trail.lists()
                                                    }
                                                    .padding(horizontal = 8.dp),
                                                verticalAlignment = Alignment.CenterVertically
                                            ) {
                                                Text("$extra more…", style = Type.note, color = look.faint)
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if (threadSections.isEmpty() && pages.isEmpty()) item(key = "empty") {
                        val line = when {
                            gateway.state.bool("synced") -> "No threads yet."
                            gateway.standing == "connecting" -> "Loading threads…"
                            else -> "Threads will show up once ${gateway.name.ifEmpty { "your gateway" }} is back."
                        }
                        Text(line, Modifier.padding(Edge.icon), style = Type.threadTitle, color = look.quiet)
                    }
                } else {
                    groups.forEachIndexed { index, group ->
                        val name = group.str("name")
                        if (index > 0) {
                            item(key = "fgap:$name") { Spacer(Modifier.height(Size.aboveProject)) }
                        }
                        stickyHeader(key = "fhead:$name") { SectionHeading(name) }
                        val items = group.rows("found")
                        items(items.size, key = { idx -> "found:$name:$idx" }) { idx ->
                            val row = items[idx]
                            val key = "found:$name:$idx"
                            val turnIndex = visibleFoundWorking.indexOf(key).coerceAtLeast(0)
                            val turnCount = visibleFoundWorking.size.coerceAtLeast(1)
                            Result(row, turnIndex, turnCount) { found(row) }
                        }
                    }
                    if (groups.isEmpty()) item(key = "no-matches") {
                        Text("No matches.", Modifier.padding(Edge.icon), style = Type.threadTitle, color = look.quiet)
                    }
                }
            }
            reorder.dragged?.let { dragged ->
                Box(Modifier.floatsAboveFinger(reorder).clearAndSetSemantics {}) {
                    ThreadRowFace(dragged.row, active = true, isDragged = true)
                }
            }
        }
        Row(
            Modifier.fillMaxWidth().padding(top = 8.dp, bottom = 8.dp).height(barHeight),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            val showClear = looking || query.isNotEmpty()
            Row(
                Modifier.weight(1f).fillMaxHeight()
                    .background(fieldGround, CircleShape)
                    .padding(start = 14.dp, end = if (showClear) 2.dp else 14.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Icon("search", Size.iconAlone)
                BasicTextField(
                    query,
                    { query = it },
                    Modifier.weight(1f)
                        .focusRequester(requester)
                        .onFocusChanged { state ->
                            if (state.isFocused) looking = true
                            else if (query.isEmpty()) looking = false
                        }
                        .semantics { contentDescription = "Jump to anything" },
                    singleLine = true,
                    textStyle = Type.threadTitle.copy(color = look.text),
                    cursorBrush = SolidColor(look.text),
                    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Go),
                    keyboardActions = KeyboardActions(onGo = { groups.firstOrNull()?.rows("found")?.firstOrNull()?.let(::found) })
                ) { field ->
                    if (query.isEmpty()) Text("Jump to anything", color = look.quiet, style = Type.threadTitle, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    field()
                }
                if (showClear) IconButton("x", "Stop looking", action = ::stop)
            }
            if (!looking) {
                BellCircle(gateway, trail.place == Place.Notifications, barHeight, fieldGround) {
                    go(Place.Notifications)
                }
                if (gateway.canOperate) {
                    var newMenu by remember { mutableStateOf(false) }
                    val source = remember { MutableInteractionSource() }
                    val pressed by source.collectIsPressedAsState()
                    val opacity by animateFloatAsState(
                        if (pressed) 0.7f else 1f,
                        tween(if (LocalStill.current) 0 else Motion.quick, easing = Motion.curve)
                    )
                    Box {
                        Box(
                            Modifier.size(barHeight).clip(CircleShape)
                                .graphicsLayer { alpha = opacity }
                                .background(look.text, CircleShape)
                                .combinedClickable(
                                    interactionSource = source,
                                    indication = null,
                                    role = Role.Button,
                                    onClick = { go(Place.New) },
                                    onLongClick = if (gateway.canCreateSpace) {
                                        { newMenu = true }
                                    } else null
                                )
                                .semantics {
                                    contentDescription = "New thread"
                                    if (trail.place == Place.New) selected = true
                                },
                            contentAlignment = Alignment.Center
                        ) {
                            Icon("square-pen", Size.iconAlone, look.ink)
                        }
                        Menu(newMenu && gateway.canCreateSpace, { newMenu = false }, 200.dp) {
                            MenuChoice("New thread", icon = { Icon("square-pen", 16.dp) }) {
                                newMenu = false
                                go(Place.New)
                            }
                            MenuChoice("New space", icon = { Icon(Icons.space, 16.dp) }) {
                                newMenu = false
                                stop()
                                gateway.openSpaceForm()
                            }
                        }
                    }
                }
            }
        }
        if (showsReachability) ReachabilitySheet(gateway) { showsReachability = false }
    }
}

@Composable
private fun SectionHeading(name: String) {
    val look = LocalLook.current
    Box(
        Modifier.fillMaxWidth().height(Size.project.grown)
            .background(look.rail)
            .padding(horizontal = Edge.icon),
        contentAlignment = Alignment.CenterStart
    ) {
        Text(
            name,
            Modifier.semantics { heading() },
            color = look.text,
            style = Type.barTitle,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun PageRow(gateway: Gateway, page: JSONObject, active: Boolean, action: () -> Unit) {
    val look = LocalLook.current
    val unread = page.str("unread")
    val ground = if (active) look.pick else look.rail
    var menu by remember { mutableStateOf(false) }
    Box {
        Row(
            Modifier.fillMaxWidth().heightIn(min = Size.thread.grown)
                .padding(top = Size.betweenThreads)
                .pick(active, look, Rounded.control)
                .combinedClickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                    onClick = action,
                    onLongClick = { menu = true }
                )
                .padding(horizontal = Edge.icon),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            Box(Modifier.size(Size.projectTile), contentAlignment = Alignment.Center) {
                Box(Modifier.size(Size.markColumn), contentAlignment = Alignment.Center) {
                    Icon(page.str("icon"), Size.markColumn, if (active) look.text else look.quiet)
                    if (unread.isNotEmpty()) {
                        Box(
                            Modifier.align(Alignment.TopEnd)
                                .offset(x = 2.dp, y = (-2).dp)
                                .size(9.dp)
                                .background(ground, CircleShape),
                            contentAlignment = Alignment.Center
                        ) {
                            Box(Modifier.size(6.dp).background(look.pageUnread(unread), CircleShape))
                        }
                    }
                }
            }
            Text(
                page.str("name"),
                Modifier.weight(1f),
                style = Type.threadTitle,
                color = if (active) look.text else look.thread,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        }
        Menu(menu, { menu = false }) {
            MenuChoice("Unpin", icon = { Icon("pin-off") }) {
                menu = false
                val ext = page.str("extension")
                val named = page.str("page").ifEmpty { null }
                gateway.pinPage(ext, named, false)
            }
        }
    }
}

@Composable
private fun BellCircle(gateway: Gateway, active: Boolean, size: Dp, ground: Color, action: () -> Unit) {
    val look = LocalLook.current
    val fill = if (active) look.pick else ground
    val news = gateway.state.str("news")
    val updating = gateway.state.str("updating")
    val label = when (news) {
        "" -> if (updating.isEmpty()) "Inbox" else "Inbox, updating"
        "needs_you" -> "Inbox, needs you"
        else -> "Inbox, new"
    }
    Box(
        Modifier.size(size).clip(CircleShape)
            .background(fill, CircleShape)
            .press(action = action)
            .semantics {
                contentDescription = label
                if (active) selected = true
            },
        contentAlignment = Alignment.Center
    ) {
        Icon(Icons.notifications, Size.iconAlone, if (active) look.text else look.quiet)
        if (news.isNotEmpty()) {
            Box(
                Modifier.offset(x = 8.dp, y = (-8).dp).size(11.dp).background(fill, CircleShape),
                contentAlignment = Alignment.Center
            ) { StateMark(news) }
        } else if (updating.isNotEmpty()) {
            Box(
                Modifier.offset(x = 8.dp, y = (-8).dp).size(12.dp).background(fill, CircleShape),
                contentAlignment = Alignment.Center
            ) { BellUpdate(updating) }
        }
    }
}

private fun Modifier.pick(active: Boolean, look: Look, corner: Dp = Rounded.card, ground: Color = look.pick) =
    if (active) background(ground, RoundedCornerShape(corner)).semantics { selected = true } else this

@Composable
private fun SectionToggle(
    name: String,
    folded: Boolean,
    hides: JSONObject?,
    modifier: Modifier,
    action: () -> Unit
) {
    val look = LocalLook.current
    val does = "${if (folded) "Expand" else "Collapse"} $name"
    val says = listOf(does, hides?.str("says").orEmpty()).filter { it.isNotEmpty() }.joinToString(", ")
    Row(
        modifier.fillMaxWidth().heightIn(min = Size.thread.grown)
            .press(action = action)
            .padding(horizontal = Edge.icon)
            .semantics { contentDescription = says },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        Text(
            name,
            color = look.quiet,
            style = Type.besideTitle.copy(fontWeight = FontWeight.Medium),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
        Icon(if (folded) "chevron-right" else "chevron-down", 13.dp, look.faint)
        hides?.let { StateMark(it.str("state")) }
    }
}

@Composable
private fun ProjectTile(
    icon: JSONObject?,
    state: String,
    working: Boolean,
    cutout: Color
) {
    val look = LocalLook.current
    Box(Modifier.size(Size.projectTile)) {
        ProjectIconView(icon, Size.projectTile)
        if (state != "quiet") {
            val isRing = state == "working" || state == "later"
            val badgeSize = if (isRing) 14.dp else 13.dp
            val offset = if (isRing) 3.5.dp else 3.dp
            Box(
                Modifier
                    .align(Alignment.BottomEnd)
                    .offset(x = offset, y = offset)
                    .size(badgeSize)
                    .background(cutout, CircleShape),
                contentAlignment = Alignment.Center
            ) {
                when (state) {
                    "working" -> CornerSpinner(working, 9.5.dp)
                    "later" -> Spacer(
                        Modifier
                            .size(9.dp)
                            .graphicsLayer { alpha = 0.85f }
                            .drawBehind {
                                val strokePx = 1.5.dp.toPx()
                                drawCircle(
                                    color = look.quiet,
                                    radius = (size.minDimension - strokePx) / 2f,
                                    style = Stroke(
                                        width = strokePx,
                                        pathEffect = PathEffect.dashPathEffect(
                                            floatArrayOf(2.dp.toPx(), 2.dp.toPx())
                                        )
                                    )
                                )
                            }
                    )
                    else -> Box(Modifier.graphicsLayer { scaleX = 0.85f; scaleY = 0.85f }) {
                        StateMark(state, working, boxSize = 10.dp)
                    }
                }
            }
        }
    }
}

@Composable
private fun ThreadRow(
    gateway: Gateway,
    acts: Acts,
    reorder: ThreadReorderState,
    position: ThreadRowPosition,
    active: Boolean,
    choose: () -> Unit
) {
    val row = position.row
    val moves = row.rows("moves").map { move ->
        CustomAccessibilityAction(move.str("name")) {
            reorder.moveByOne(gateway, position.thread, move.str("do"))
            true
        }
    }
    Box(
        Modifier.padding(top = Size.betweenThreads)
            .graphicsLayer { alpha = if (reorder.dragged?.thread == position.thread) 0.45f else 1f }
    ) {
        ThreadRowFace(
            row, active,
            Modifier.combinedClickable(
                interactionSource = remember { MutableInteractionSource() }, indication = null,
                onClick = choose, onLongClick = { reorder.holds(position) }
            ).clearAndSetSemantics {
                contentDescription = row.str("aloud")
                customActions = moves
            }
        )
        ThreadMenu(gateway, acts, position.thread, reorder.openMenu == position.id) { reorder.openMenu = null }
    }
}

@Composable
private fun ThreadRowFace(
    row: JSONObject,
    active: Boolean,
    modifier: Modifier = Modifier,
    isDragged: Boolean = false
) {
    val look = LocalLook.current
    val ground = when {
        isDragged -> look.raise3
        active -> look.pick
        else -> look.rail
    }
    val bold = row.bool("for_you")
    val state = row.str("state")
    val asks = if (state == "needs_you") row.str("asks") else ""
    val isTwoLine = asks.isNotEmpty()
    val height = if (isTwoLine) Size.needsYouThread else Size.thread
    val detail = row.str("detail")
    val pr = row.obj("pr")

    Row(
        Modifier.fillMaxWidth().heightIn(min = height.grown)
            .pick(active, look, Rounded.control, ground)
            .then(modifier)
            .padding(horizontal = Edge.icon)
            .padding(vertical = if (isTwoLine) 9.dp else 0.dp),
        verticalAlignment = if (isTwoLine) Alignment.Top else Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        Box(Modifier.padding(top = if (isTwoLine) 2.dp else 0.dp)) {
            ProjectTile(row.obj("project_icon"), state, row.bool("working"), ground)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Text(
                    row.str("title"),
                    Modifier.weight(1f),
                    color = if (active || bold) look.text else look.thread,
                    style = if (bold) Type.threadTitle.copy(fontWeight = FontWeight.SemiBold) else Type.threadTitle,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                if (pr != null || detail.isNotEmpty()) {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        pr?.let { PullRequestIcon(it) }
                        Beside(detail, Modifier)
                    }
                }
            }
            if (isTwoLine) {
                Text(
                    asks,
                    color = look.quiet,
                    style = Type.besideTitle,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
    }
}

@Composable
private fun Beside(words: String, modifier: Modifier = Modifier.widthIn(max = 96.dp)) {
    if (words.isNotEmpty()) Text(
        words,
        modifier,
        color = LocalLook.current.faint,
        style = Type.besideTitle.copy(fontFeatureSettings = "tnum"),
        maxLines = 1,
        overflow = TextOverflow.Ellipsis
    )
}

@Composable
private fun Result(row: JSONObject, turnIndex: Int, turnCount: Int, choose: () -> Unit) {
    val look = LocalLook.current
    Row(
        Modifier.fillMaxWidth().heightIn(min = Size.thread.grown).press(action = choose).padding(horizontal = Edge.icon),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Edge.markGap)
    ) {
        val projectIcon = row.obj("project_icon")
        if (projectIcon != null) {
            Box(Modifier.width(Size.markColumn), contentAlignment = Alignment.Center) {
                ProjectIconView(projectIcon, 18.dp)
            }
        } else if (!row.isNull("icon")) {
            Box(Modifier.width(Size.markColumn), contentAlignment = Alignment.Center) {
                Icon(row.str("icon"))
            }
        } else {
            StateMark(row.str("state"), row.bool("working"), turnIndex, turnCount, Size.markColumn)
        }
        val title = @Composable { modifier: Modifier ->
            Text(row.str("title"), modifier, color = if (row.bool("archived")) look.quiet else look.text,
                style = Type.threadTitle, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (LocalDensity.current.isLargeText) Column(Modifier.weight(1f).padding(vertical = 5.dp)) {
            title(Modifier)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Beside(row.str("detail"), Modifier.weight(1f, fill = false))
                Beside(row.str("age"), Modifier)
            }
        } else {
            title(Modifier.weight(1f))
            Beside(row.str("detail"))
            Beside(row.str("age"), Modifier)
        }
    }
}

@Composable
private fun ConnectionBox(gateway: Gateway, device: String, action: () -> Unit) {
    val look = LocalLook.current
    val context = LocalContext.current
    val isNoInternet = gateway.standing == "offline" && !gateway.isNetworkSatisfied
    val isTooOld = gateway.standing == "too_old"
    val iconName = if (isTooOld) Icons.updateAvailable else Icons.offline
    val iconColor = if (isTooOld) look.needsYou else look.failed
    val words = if (isNoInternet) "No internet" else gateway.cutOff(device) ?: "Can't reach ${gateway.name.ifEmpty { "your gateway" }}"
    val unsent = if (!isTooOld && gateway.outboxWaiting > 0) "${gateway.outboxWaiting} unsent" else null
    val description = if (unsent != null) "$words, $unsent" else words
    val ground = if (look.isDark) look.raise else look.raise2

    Row(
        Modifier.fillMaxWidth().heightIn(min = Size.row.grown)
            .background(ground, RoundedCornerShape(14.dp)),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Row(
            Modifier.weight(1f).heightIn(min = Size.row.grown)
                .press(action = action)
                .clearAndSetSemantics { contentDescription = description },
            verticalAlignment = Alignment.CenterVertically
        ) {
            Box(
                Modifier.padding(start = Edge.icon, end = 10.dp).width(Size.projectTile),
                contentAlignment = Alignment.Center
            ) {
                Icon(iconName, Size.markColumn, iconColor)
            }
            Text(
                words,
                Modifier.weight(1f),
                style = Type.reading,
                color = look.text,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            if (unsent != null) {
                Text(
                    unsent,
                    Modifier.padding(start = 8.dp),
                    style = Type.besideTitle.copy(fontFeatureSettings = "tnum"),
                    color = look.quiet,
                    maxLines = 1
                )
            }
            if (!isTooOld && !isNoInternet) {
                Box(Modifier.padding(start = 6.dp, end = 10.dp), contentAlignment = Alignment.Center) {
                    Icon("chevron-right", 16.dp, look.quiet)
                }
            } else if (!isTooOld) {
                Spacer(Modifier.width(14.dp))
            }
        }
        if (isTooOld) {
            Box(
                Modifier.heightIn(min = Size.row.grown)
                    .press { openAppUpdate(context) }
                    .padding(start = 8.dp, end = 6.dp),
                contentAlignment = Alignment.Center
            ) {
                Box(
                    Modifier.heightIn(min = 32.dp)
                        .background(look.text, RoundedCornerShape(10.dp))
                        .padding(horizontal = 14.dp),
                    contentAlignment = Alignment.Center
                ) {
                    Text("Update", style = Type.sans(Size.control, FontWeight.SemiBold), color = look.ink)
                }
            }
        }
    }
}
