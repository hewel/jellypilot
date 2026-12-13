@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package io.github.hewel.jellypilot.ui

import android.Manifest
import android.content.Context
import android.os.Build
import android.view.accessibility.AccessibilityManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.chrisbanes.haze.rememberHazeState
import io.github.hewel.jellypilot.AppViewModel
import io.github.hewel.jellypilot.LocalNetworkPermissionApi
import io.github.hewel.jellypilot.R
import io.github.hewel.jellypilot.openAppSettings

@Composable
internal fun PilotApp(model: AppViewModel, playerContent: @Composable () -> Unit) {
  val state by model.state.collectAsStateWithLifecycle()
  val context = LocalContext.current
  val localNetworkLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
    model.onLocalNetworkPermissionResult(it)
  }
  val nonce = state.localNetworkPromptNonce
  LaunchedEffect(nonce) {
    if (nonce > 0 && Build.VERSION.SDK_INT >= LocalNetworkPermissionApi && model.consumeLocalNetworkPrompt(nonce)) {
      localNetworkLauncher.launch(Manifest.permission.ACCESS_LOCAL_NETWORK)
    }
  }
  val detailNavigationEpoch = model.detailNavigationEpoch
  val routeState = rememberSaveableStateHolder()
  val scopeKey = state.activeProfileKey ?: state.profiles.firstOrNull { it.active }?.key ?: state.activeName.orEmpty()
  var sourceDestination by rememberSaveable(scopeKey) { mutableStateOf(Destination.Home) }
  SideEffect { if (state.destination != Destination.Search) sourceDestination = state.destination }
  val homeScroll = key(scopeKey) { rememberLazyListState() }
  // Retained routes keep their grid; a same-handle query reset creates a fresh
  // grid before any new-revision viewport effect can report old geometry.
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
  BackHandler(state.remoteController != null || state.showSignIn || (state.detail != null && !imeVisible) || state.showPlayer || (state.detail == null && state.destination == Destination.Search) ||
    (state.detail == null && state.destination == Destination.Account && state.accountPage != AccountPage.Overview)) {
    if (state.showSignIn) model.loginBack() else model.back()
  }
  val dark = when (state.preferences.theme) {
    ThemePreference.System -> isSystemInDarkTheme()
    ThemePreference.Dark -> true
    ThemePreference.Light -> false
  }
  val sheetHost = rememberPhoneBrowseSheetHost()
  val phoneSheetOpen = sheetHost.hasActiveSheet
  @Composable fun BrowsePage(page: AppUiState) {
    @Composable fun PageContent(rail: Boolean) {
      val pushed = page.detail != null || page.destination == Destination.Search ||
        (page.destination == Destination.Account && page.accountPage != AccountPage.Overview)
      val immersive = !rail && (page.detail != null || (page.destination == Destination.Home && page.activeName != null))
      val dock = page.destination.takeUnless { rail || pushed }
      val collectionFeedback = page.detail == null && page.activeName != null && (page.destination == Destination.Lists ||
        (page.destination == Destination.Account && page.accountPage == AccountPage.History))
      val error = page.error?.takeUnless { collectionFeedback }
      Row(Modifier.fillMaxSize()) {
        if (rail) BrowseRail(if (page.destination == Destination.Search) sourceDestination else page.destination, model::navigate)
        Column(Modifier.weight(1f)) {
          if (!immersive || error != null) Spacer(Modifier.windowInsetsTopHeight(WindowInsets.statusBars))
          if (error != null) {
            Surface(color = MaterialTheme.colorScheme.errorContainer) {
              Row(Modifier.fillMaxWidth().padding(start = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(error, Modifier.weight(1f), color = MaterialTheme.colorScheme.onErrorContainer, style = MaterialTheme.typography.bodyMedium)
                if (page.localNetworkPermissionBlocked) {
                  TextButton(onClick = { context.openAppSettings() }) { Text(stringResource(R.string.open_app_settings)) }
                }
                IconButton(onClick = model::dismissError) { PilotIcon(R.drawable.ic_x, stringResource(R.string.close)) }
              }
            }
          }
          BrowseViewport(dock, page.preferences.reducedMotion, model::navigate, Modifier.weight(1f).fillMaxWidth()) {
            val routeKey = page.detail?.let { "detail:${it.id}" }
              ?: if (page.destination == Destination.Account) "${page.destination}:${page.accountPage}" else page.destination.name
            routeState.SaveableStateProvider("$scopeKey:$routeKey") {
              when {
                page.detail != null -> DetailScreen(page, model, tablet = rail)
                page.destination == Destination.Account -> AccountScreen(page, model)
                page.activeName == null -> EmptyState(
                  stringResource(R.string.offline_home), stringResource(R.string.not_connected), stringResource(R.string.sign_in),
                  Modifier.align(Alignment.Center).padding(bottom = LocalBottomNavInset.current).verticalScroll(rememberScrollState()),
                  R.drawable.ic_server, model::addAccount,
                )
                page.destination == Destination.Home -> HomeScreen(page, model, homeScroll, tablet = rail)
                page.destination == Destination.Lists -> ListsScreen(page, model)
                page.destination == Destination.Library -> LibraryScreen(page, model, libraryGrid)
                page.destination == Destination.Search -> SearchScreen(page, model, searchGrid)
              }
            }
            page.notice?.let { notice ->
              Snackbar(Modifier.align(Alignment.BottomCenter).padding(bottom = LocalBottomNavInset.current).padding(16.dp),
                dismissAction = { IconButton(onClick = model::dismissNotice) { PilotIcon(R.drawable.ic_x, stringResource(R.string.close)) } },
              ) { Text(notice) }
            }
            val browseVisible = page.detail == null && (page.destination == Destination.Library || page.destination == Destination.Search)
            if (!collectionFeedback && (page.busy || (browseVisible && page.browser.refreshing))) {
              LinearProgressIndicator(Modifier.fillMaxWidth().align(Alignment.TopCenter))
            }
          }
          if (dock == null) Spacer(Modifier.windowInsetsBottomHeight(WindowInsets.navigationBars))
        }
      }
      // Keep light system icons readable after the hero scrolls off the light canvas.
      if (immersive && !dark) {
        val status = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
        if (status > 0.dp) Spacer(Modifier.fillMaxWidth().height(status + 12.dp).background(
          Brush.verticalGradient(0f to PilotPlayerTokens.chip, 0.6f to PilotPlayerTokens.back, 1f to Color.Transparent),
        ))
      }
    }
    BoxWithConstraints(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))) {
      val rail = maxWidth >= 600.dp
      val useBlur = browseBlurEnabled(page.preferences.reducedMotion)
      val sheetBackdrop = if (!rail && useBlur) rememberHazeState() else null
      // A retained preview must never register a restored sheet on the active route.
      val host = if (LocalBackPreview.current) rememberPhoneBrowseSheetHost() else sheetHost
      CompositionLocalProvider(
        LocalPhoneBrowseLayout provides !rail,
        LocalPhoneBrowseSheetHost provides if (rail) null else host,
      ) {
        Box(Modifier.fillMaxSize().sheetBackground(host, sheetBackdrop)) { PageContent(rail) }
        PhoneBrowseSheetHostLayer(host, sheetBackdrop, useBlur)
      }
    }
  }
  PilotTheme(dark = dark) {
    Surface(color = MaterialTheme.colorScheme.background, modifier = Modifier.fillMaxSize()) {
      if (state.showSignIn) ServerConnectionScreen(
        state, model::loginBack, model::changeLoginServer, model::changeLoginUsername,
        model::changeLoginPassword, model::changeLoginRemember, model::changeLoginProvider,
        model::connectLoginServer, model::submitLogin, model::submitQuickConnect, model::continueLoginManually,
        localNetworkBlocked = state.localNetworkPermissionBlocked, onOpenAppSettings = { context.openAppSettings() },
      )
      else if (state.remoteController != null) RemoteControlScreen(
        state.remoteController!!, model::back, model::refreshRemoteController, model::selectRemoteTarget,
        model::sendRemoteCommand, model::playRemoteItem,
        catalogEpisode = state.remoteCatalogEpisode(),
      )
      else if (state.showPlayer) playerContent()
      else DetailPredictiveBack(
        current = state,
        pageKey = { page -> "$scopeKey:${page.detail?.let { "detail:${it.id}" } ?: "${page.destination}:${page.accountPage}"}" },
        route = "$scopeKey:${state.destination}:${state.detail?.id}:$detailNavigationEpoch",
        enabled = state.detail != null && !imeVisible && !phoneSheetOpen,
        reducedMotion = state.preferences.reducedMotion,
        previous = model::detailBackPreview,
        canCommit = {
          val current = model.state.value
          model.detailNavigationEpoch == detailNavigationEpoch && current.detail != null &&
            !current.showPlayer && !current.showSignIn && current.remoteController == null
        },
        onBack = model::back,
      ) { page -> BrowsePage(page) }
    }
  }
}

/** Time-limited controls remain available while a screen reader is exploring them. */
@Composable
internal fun rememberTouchExploration(): Boolean {
  val context = LocalContext.current
  val manager = remember(context) { context.getSystemService(Context.ACCESSIBILITY_SERVICE) as AccessibilityManager }
  var enabled by remember(manager) { mutableStateOf(manager.isTouchExplorationEnabled) }
  DisposableEffect(manager) {
    val listener = AccessibilityManager.TouchExplorationStateChangeListener { enabled = it }
    manager.addTouchExplorationStateChangeListener(listener)
    onDispose { manager.removeTouchExplorationStateChangeListener(listener) }
  }
  return enabled
}
