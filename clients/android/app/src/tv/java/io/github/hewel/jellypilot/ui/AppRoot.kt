@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package io.github.hewel.jellypilot.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusRestorer
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.hewel.jellypilot.AppViewModel
import io.github.hewel.jellypilot.R
import io.github.hewel.jellypilot.openAppSettings
import kotlinx.coroutines.launch

@Composable
internal fun AppRoot(model: AppViewModel, playerContent: @Composable () -> Unit) {
  TvPilotApp(model, playerContent)
}

@Composable
private fun TvPilotApp(model: AppViewModel, playerContent: @Composable () -> Unit) {
  val state by model.state.collectAsStateWithLifecycle()
  val routeState = rememberSaveableStateHolder()
  val scopeKey = state.activeProfileKey ?: state.profiles.firstOrNull { it.active }?.key ?: state.activeName.orEmpty()
  val homeScroll = key(scopeKey) { rememberLazyListState() }
  var libraryViewport by rememberSaveable(scopeKey) { mutableStateOf("") }
  var searchViewport by rememberSaveable(scopeKey) { mutableStateOf("") }
  val viewport = "${state.browser.generation}:${state.browser.viewportRevision}"
  val libraryKey = if (state.destination == Destination.Library && state.browser.generation != 0L) viewport else libraryViewport
  val searchKey = if (state.destination == Destination.Search && state.browser.generation != 0L) viewport else searchViewport
  SideEffect {
    libraryViewport = libraryKey
    searchViewport = searchKey
  }
  val libraryGrid = key(scopeKey, libraryKey) { rememberLazyGridState() }
  val searchGrid = key(scopeKey, searchKey) { rememberLazyGridState() }
  val imeVisible = WindowInsets.isImeVisible

  BackHandler(
    state.remoteController != null ||
      state.showSignIn ||
      (state.detail != null && !imeVisible) ||
      state.showPlayer ||
      (state.detail == null && state.destination != Destination.Home),
  ) {
    when {
      state.showSignIn -> model.loginBack()
      state.showPlayer || state.detail != null || state.remoteController != null -> model.back()
      state.destination == Destination.Account && state.accountPage != AccountPage.Overview -> model.back()
      else -> model.navigate(Destination.Home)
    }
  }

  // Android TV always runs on pure OLED dark canvas matching Desktop.
  val context = LocalContext.current
  PilotTheme(dark = true) {
    Surface(color = Color.Black, modifier = Modifier.fillMaxSize()) {
      when {
        state.showSignIn -> ServerConnectionScreen(
          state,
          model::loginBack,
          model::changeLoginServer,
          model::changeLoginUsername,
          model::changeLoginPassword,
          model::changeLoginRemember,
          model::changeLoginProvider,
          model::connectLoginServer,
          model::submitLogin,
          model::submitQuickConnect,
          model::continueLoginManually,
          localNetworkBlocked = state.localNetworkPermissionBlocked,
          onOpenAppSettings = { context.openAppSettings() },
        )
        state.showPlayer -> playerContent()
        state.remoteController != null -> RemoteControlScreen(
          state.remoteController!!,
          model::back,
          model::refreshRemoteController,
          model::selectRemoteTarget,
          model::sendRemoteCommand,
          model::playRemoteItem,
          catalogEpisode = state.remoteCatalogEpisode(),
        )
        else -> TvBrowseShell(
          page = state,
          model = model,
          routeState = routeState,
          scopeKey = scopeKey,
          homeScroll = homeScroll,
          libraryGrid = libraryGrid,
          searchGrid = searchGrid,
        )
      }
    }
  }
}

@OptIn(ExperimentalComposeUiApi::class)
@Composable
private fun TvBrowseShell(
  page: AppUiState,
  model: AppViewModel,
  routeState: androidx.compose.runtime.saveable.SaveableStateHolder,
  scopeKey: String,
  homeScroll: androidx.compose.foundation.lazy.LazyListState,
  libraryGrid: androidx.compose.foundation.lazy.grid.LazyGridState,
  searchGrid: androidx.compose.foundation.lazy.grid.LazyGridState,
) {
  val sheetHost = rememberPhoneBrowseSheetHost()
  val sidebarFocus = remember { FocusRequester() }
  val collapsedPillFocus = remember { FocusRequester() }
  val homeHeroPlayFocus = remember { FocusRequester() }
  val homeFirstShelfFocus = remember { FocusRequester() }
  val contentFocus = remember { FocusRequester() }
  var sidebarExpanded by remember { mutableStateOf(false) }
  val coroutineScope = rememberCoroutineScope()

  fun returnFocusToContent() {
    sidebarExpanded = false
    coroutineScope.launch {
      withFrameNanos { }
      if (page.detail == null && page.destination == Destination.Home) {
        val target = if (homeScroll.firstVisibleItemIndex == 0 &&
          (page.featured.isNotEmpty() || page.homeRows.any { it.items.isNotEmpty() })
        ) {
          homeHeroPlayFocus
        } else {
          homeFirstShelfFocus
        }
        val ok = runCatching { target.requestFocus(); true }.getOrDefault(false)
        if (!ok) runCatching { homeFirstShelfFocus.requestFocus() }
      } else {
        runCatching { contentFocus.requestFocus() }
      }
    }
  }

  // Collapse sidebar when navigating into detail or signing out.
  LaunchedEffect(page.detail != null, page.activeName == null) {
    if (page.detail != null || page.activeName == null) {
      sidebarExpanded = false
    }
  }

  // Pressing Back while the sidebar is open collapses it back into the single pill.
  BackHandler(enabled = sidebarExpanded) {
    returnFocusToContent()
  }

  // Pressing Back while scrolled down on Home returns smoothly to top Hero
  // instead of immediately exiting the app.
  BackHandler(
    enabled = !sidebarExpanded && page.detail == null && page.destination == Destination.Home && homeScroll.firstVisibleItemIndex > 0,
  ) {
    coroutineScope.launch {
      homeScroll.animateScrollToItem(0, 0)
      runCatching { homeHeroPlayFocus.requestFocus() }
    }
  }

  CompositionLocalProvider(LocalPhoneBrowseSheetHost provides sheetHost) {
    val showSideNav = page.detail == null && page.activeName != null
    val isHome = showSideNav && page.destination == Destination.Home
    val routeKey = page.detail?.let { "detail:${it.id}" }
      ?: if (page.destination == Destination.Account) "${page.destination}:${page.accountPage}" else page.destination.name

    @Composable
    fun RouteBody(modifier: Modifier) {
      Box(modifier) {
        routeState.SaveableStateProvider("$scopeKey:$routeKey") {
          when {
            page.detail != null -> DetailScreen(page, model, tablet = true)
            page.destination == Destination.Account -> AccountScreen(page, model)
            page.activeName == null -> EmptyState(
              stringResource(R.string.offline_home),
              stringResource(R.string.not_connected),
              stringResource(R.string.sign_in),
              Modifier.align(Alignment.Center).verticalScroll(rememberScrollState()),
              R.drawable.ic_server,
              model::addAccount,
            )
            page.destination == Destination.Home -> TvHomeScreen(
              state = page,
              model = model,
              scroll = homeScroll,
              sidebarFocus = collapsedPillFocus,
              heroPlayFocus = homeHeroPlayFocus,
              firstShelfFocus = homeFirstShelfFocus,
              onOpenSidebar = { sidebarExpanded = true },
              onHeroReady = { sidebarExpanded = false },
            )
            page.destination == Destination.Lists -> ListsScreen(page, model)
            page.destination == Destination.Library -> LibraryScreen(page, model, libraryGrid)
            page.destination == Destination.Search -> SearchScreen(page, model, searchGrid)
          }
        }
      }
    }

    Box(Modifier.fillMaxSize().background(Color.Black)) {
      // Full-bleed Home uses left gutter inside TvHomeScreen so hero artwork spans 100% edge-to-edge.
      // Non-Home pages leave a clean 68dp margin for the collapsed single-icon side pill.
      val contentModifier = when {
        !showSideNav -> Modifier.fillMaxSize()
        isHome -> Modifier.fillMaxSize()
        else -> Modifier
          .fillMaxSize()
          .padding(start = 68.dp)
          .focusRequester(contentFocus)
      }
      RouteBody(contentModifier)

      if (showSideNav) {
        // Subtle scrim behind the expanded side navigation panel.
        AnimatedVisibility(
          visible = sidebarExpanded,
          enter = fadeIn(tween(180)),
          exit = fadeOut(tween(150)),
          modifier = Modifier.fillMaxSize(),
        ) {
          Box(
            Modifier
              .fillMaxSize()
              .background(
                Brush.horizontalGradient(
                  0f to Color.Black.copy(alpha = 0.88f),
                  0.30f to Color.Black.copy(alpha = 0.56f),
                  0.62f to Color.Black.copy(alpha = 0.14f),
                  1f to Color.Transparent,
                ),
              ),
          )
        }

        TvCollapsibleSideNav(
          page = page,
          model = model,
          expanded = sidebarExpanded,
          collapsedPillFocus = collapsedPillFocus,
          expandedItemFocus = sidebarFocus,
          onExpand = { sidebarExpanded = true },
          onCollapse = { returnFocusToContent() },
          modifier = Modifier
            .align(Alignment.CenterStart)
            .padding(start = 14.dp),
        )
      }

      page.error?.let { error ->
        Surface(
          color = MaterialTheme.colorScheme.errorContainer,
          shape = MaterialTheme.shapes.medium,
          modifier = Modifier
            .align(Alignment.BottomCenter)
            .padding(24.dp)
            .widthIn(max = 560.dp),
        ) {
          Row(Modifier.padding(horizontal = 16.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(error, Modifier.weight(1f), color = MaterialTheme.colorScheme.onErrorContainer, style = MaterialTheme.typography.bodyMedium)
            IconButton(onClick = model::dismissError) { PilotIcon(R.drawable.ic_x, stringResource(R.string.close)) }
          }
        }
      }

      page.notice?.let { notice ->
        Snackbar(
          Modifier.align(Alignment.BottomCenter).padding(24.dp).widthIn(max = 520.dp),
          dismissAction = { IconButton(onClick = model::dismissNotice) { PilotIcon(R.drawable.ic_x, stringResource(R.string.close)) } },
        ) { Text(notice) }
      }

      if (page.busy) {
        LinearProgressIndicator(
          modifier = Modifier.fillMaxWidth().height(2.dp).align(Alignment.TopCenter),
          color = Color.White,
          trackColor = Color.Transparent,
        )
      }
    }
    PhoneBrowseSheetHostLayer(sheetHost, backdrop = null, useBlur = false)
  }
}

@OptIn(ExperimentalComposeUiApi::class)
@Composable
private fun TvCollapsibleSideNav(
  page: AppUiState,
  model: AppViewModel,
  expanded: Boolean,
  collapsedPillFocus: FocusRequester,
  expandedItemFocus: FocusRequester,
  onExpand: () -> Unit,
  onCollapse: () -> Unit,
  modifier: Modifier = Modifier,
) {
  val activeIcon = when (page.destination) {
    Destination.Home -> R.drawable.ic_home
    Destination.Library -> R.drawable.ic_folder
    Destination.Lists -> R.drawable.ic_bookmark
    Destination.Search -> R.drawable.ic_search
    Destination.Account -> R.drawable.ic_settings
  }

  // Avoid auto-expanding on frame 0 before Home content finishes loading and takes initial focus.
  var allowAutoExpand by remember { mutableStateOf(false) }
  LaunchedEffect(Unit) {
    kotlinx.coroutines.delay(900L)
    allowAutoExpand = true
  }

  // Transfer focus into the expanded rail as soon as it opens.
  LaunchedEffect(expanded) {
    if (expanded) {
      withFrameNanos { }
      runCatching { expandedItemFocus.requestFocus() }
    }
  }

  Box(modifier = modifier, contentAlignment = Alignment.CenterStart) {
    if (!expanded) {
      // Single compact floating side button (collapses the entire nav rail into one icon pill).
      // Pressing Left from content lands here and immediately expands the side rail.
      var pillFocused by remember { mutableStateOf(false) }
      Surface(
        shape = CircleShape,
        color = if (pillFocused) Color.White else Color(0xCC111116),
        border = BorderStroke(if (pillFocused) 2.dp else 1.dp, if (pillFocused) Color(0xFF90CAF9) else Color.White.copy(alpha = 0.20f)),
        modifier = Modifier
          .size(46.dp)
          .focusRequester(collapsedPillFocus)
          .onFocusChanged {
            pillFocused = it.isFocused
            if (it.isFocused && allowAutoExpand) onExpand()
          }
          .clickable(onClick = onExpand),
      ) {
        Box(contentAlignment = Alignment.Center) {
          PilotIcon(
            activeIcon,
            stringResource(R.string.home),
            Modifier.size(20.dp),
            if (pillFocused) Color(0xFF0A0A0A) else Color.White,
          )
        }
      }
    } else {
      var railHadFocus by remember { mutableStateOf(false) }
      Surface(
        shape = RoundedCornerShape(26.dp),
        color = Color(0xE6111116),
        border = BorderStroke(1.dp, Color.White.copy(alpha = 0.16f)),
        modifier = Modifier
          .focusGroup()
          .onFocusChanged { state ->
            if (state.hasFocus) {
              railHadFocus = true
            } else if (railHadFocus) {
              onCollapse()
            }
          }
          .onPreviewKeyEvent { event ->
            if (event.type == KeyEventType.KeyDown && event.key == Key.DirectionRight) {
              onCollapse()
              true
            } else {
              false
            }
          },
      ) {
        Column(
          modifier = Modifier
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 8.dp, vertical = 10.dp),
          verticalArrangement = Arrangement.spacedBy(6.dp),
          horizontalAlignment = Alignment.Start,
        ) {
          val visibleLibraries = page.libraries.take(6)
          val matchedLibraryId = visibleLibraries.firstOrNull {
            page.destination == Destination.Library && page.libraryId == it.id
          }?.id
          val isHomeActive = page.destination == Destination.Home
          val homeTakesFocus = isHomeActive || (page.destination == Destination.Library && matchedLibraryId == null)
          TvSideNavItem(
            icon = R.drawable.ic_home,
            label = stringResource(R.string.home),
            selected = isHomeActive,
            modifier = if (homeTakesFocus) Modifier.focusRequester(expandedItemFocus) else Modifier,
            onClick = {
              model.navigate(Destination.Home)
              onCollapse()
            },
          )
          visibleLibraries.forEach { lib ->
            val active = matchedLibraryId == lib.id
            TvSideNavItem(
              icon = R.drawable.ic_folder,
              label = lib.title,
              selected = active,
              modifier = if (active) Modifier.focusRequester(expandedItemFocus) else Modifier,
              onClick = {
                model.openHomeLibrary(lib.id)
                onCollapse()
              },
            )
          }
          val isListsActive = page.destination == Destination.Lists
          TvSideNavItem(
            icon = R.drawable.ic_bookmark,
            label = stringResource(R.string.tv_lists),
            selected = isListsActive,
            modifier = if (isListsActive) Modifier.focusRequester(expandedItemFocus) else Modifier,
            onClick = {
              model.navigate(Destination.Lists)
              onCollapse()
            },
          )

          Box(
            Modifier
              .padding(vertical = 4.dp, horizontal = 8.dp)
              .width(28.dp)
              .height(1.dp)
              .background(Color.White.copy(alpha = 0.14f)),
          )

          val isSearchActive = page.destination == Destination.Search
          TvSideNavItem(
            icon = R.drawable.ic_search,
            label = stringResource(R.string.search),
            selected = isSearchActive,
            modifier = if (isSearchActive) Modifier.focusRequester(expandedItemFocus) else Modifier,
            onClick = {
              model.navigate(Destination.Search)
              onCollapse()
            },
          )
          TvSideNavItem(
            icon = R.drawable.ic_refresh,
            label = stringResource(R.string.retry),
            selected = false,
            onClick = {
              model.refresh()
              onCollapse()
            },
          )
          val isAccountActive = page.destination == Destination.Account
          TvSideNavItem(
            icon = R.drawable.ic_settings,
            label = stringResource(R.string.settings),
            selected = isAccountActive,
            modifier = if (isAccountActive) Modifier.focusRequester(expandedItemFocus) else Modifier,
            onClick = {
              model.navigate(Destination.Account)
              onCollapse()
            },
          )
        }
      }
    }
  }
}

@Composable
private fun TvSideNavItem(
  icon: Int,
  label: String,
  selected: Boolean,
  modifier: Modifier = Modifier,
  onClick: () -> Unit,
) {
  var focused by remember { mutableStateOf(false) }
  val bg by animateColorAsState(
    targetValue = when {
      focused -> Color.White
      selected -> Color.White.copy(alpha = 0.16f)
      else -> Color.Transparent
    },
    animationSpec = tween(150),
    label = "sideNavBg",
  )
  val contentColor by animateColorAsState(
    targetValue = when {
      focused -> Color(0xFF0A0A0A)
      selected -> Color.White
      else -> Color.White.copy(alpha = 0.76f)
    },
    animationSpec = tween(150),
    label = "sideNavFg",
  )
  val scale by animateFloatAsState(if (focused) 1.04f else 1f, tween(130), label = "sideNavScale")
  Row(
    modifier = modifier
      .graphicsLayer {
        scaleX = scale
        scaleY = scale
      }
      .clip(CircleShape)
      .background(bg)
      .then(if (focused) Modifier.border(2.dp, Color(0xFF90CAF9), CircleShape) else Modifier)
      .onFocusChanged { focused = it.isFocused }
      .clickable(onClick = onClick)
      .padding(horizontal = if (focused) 16.dp else 11.dp, vertical = 10.dp),
    verticalAlignment = Alignment.CenterVertically,
  ) {
    PilotIcon(icon, label, Modifier.size(20.dp), contentColor)
    // Label expands sideways ONLY when this item is focused/selected.
    AnimatedVisibility(
      visible = focused,
      enter = expandHorizontally(tween(170)) + fadeIn(tween(140)),
      exit = shrinkHorizontally(tween(140)) + fadeOut(tween(110)),
    ) {
      Row {
        Spacer(Modifier.width(10.dp))
        Text(
          text = label,
          color = contentColor,
          style = MaterialTheme.typography.labelLarge.copy(fontWeight = FontWeight.SemiBold),
          maxLines = 1,
          overflow = TextOverflow.Ellipsis,
        )
      }
    }
  }
}
