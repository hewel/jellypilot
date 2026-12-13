package io.github.hewel.jellypilot.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.hewel.jellypilot.R

internal data class AccountActions(
  val openPage: (AccountPage) -> Unit,
  val activate: (String) -> Unit,
  val disconnect: () -> Unit,
  val signOut: (String, Boolean) -> Unit,
  val add: () -> Unit,
  val changePreferences: (PreferencesUi) -> Unit,
  val retryCleanup: () -> Unit,
  val retryWatchlistCleanup: (String) -> Unit,
  val retryConnectionCheck: () -> Unit,
  val remoteControl: () -> Unit,
  val personalLists: () -> Unit,
)

private fun AppUiState.currentSavedConnection(): ProfileUi? = profiles.firstOrNull { it.active }
  ?: if (activeName == null) profiles.firstOrNull { it.key == selectedProfileKey } else null

private val AppUiState.accountActionsEnabled: Boolean
  get() = !loginBusy && !signOutCleanupPending

@Composable
internal fun AccountOverview(state: AppUiState, actions: AccountActions, connectionsOnly: Boolean = false) {
  var signOutKey by rememberSaveable { mutableStateOf<String?>(null) }
  val current = state.currentSavedConnection()
  val active = state.activeName != null
  val inset = if (connectionsOnly) 0.dp else LocalBottomNavInset.current
  LazyColumn(
    modifier = Modifier.fillMaxWidth(),
    contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 16.dp + inset),
    verticalArrangement = Arrangement.spacedBy(12.dp),
  ) {
    if (!connectionsOnly) item(key = "identity") {
      AccountGroup {
        AccountIdentity(state, current, Modifier.clickable(role = Role.Button) { actions.openPage(AccountPage.CurrentAccount) }, showChevron = true)
      }
    }
    if (state.signOutCleanupPending) item(key = "sign-out-cleanup") {
      AccountCleanupNotice(R.string.sdk_sign_out_cleanup_pending, !state.loginBusy, actions.retryCleanup)
    } else if ((active && state.connectionHealth != ConnectionHealth.Connected) || (!active && current != null)) {
      item(key = "connection-check") { AccountConnectionStatus(state, current, actions) }
    }
    items(state.watchlistCleanupKeys, key = { "watchlist-cleanup:$it" }) { key ->
      AccountCleanupNotice(R.string.watchlist_cleanup_pending, !state.loginBusy) { actions.retryWatchlistCleanup(key) }
    }
    if (state.loginBusy) item(key = "operation") { AccountOperationProgress(state.preferences.reducedMotion) }
    if (!connectionsOnly) item(key = "destinations") {
      AccountGroup {
        if (state.connectionHealth.failed || (!active && current != null)) {
          AccountLink(stringResource(R.string.personal_lists), R.drawable.ic_bookmark, open = actions.personalLists)
          AccountDivider()
        }
        AccountLink(stringResource(R.string.settings), R.drawable.ic_settings) { actions.openPage(AccountPage.Settings) }
        AccountDivider()
        AccountLink(stringResource(R.string.remote_control), R.drawable.ic_device_tv,
          subtitle = stringResource(R.string.account_remote_playback_hint), enabled = active && state.accountActionsEnabled,
          open = actions.remoteControl)
      }
    }
    item(key = "connections") {
      Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (!connectionsOnly) Row(
          Modifier.fillMaxWidth().padding(start = 4.dp), verticalAlignment = Alignment.CenterVertically,
          horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
          Text(stringResource(R.string.saved_connections), Modifier.weight(1f).semantics { heading() },
            color = LocalPilotColors.current.metadata, style = MaterialTheme.typography.bodySmall)
          if (state.profiles.isNotEmpty()) TextButton(
            onClick = { actions.openPage(AccountPage.Connections) },
            modifier = Modifier.heightIn(min = 48.dp),
            colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.secondary),
          ) { Text(stringResource(R.string.manage)) }
        }
        AccountGroup {
          if (state.profiles.isEmpty()) {
            Text(stringResource(R.string.no_saved_accounts), Modifier.padding(16.dp),
              style = MaterialTheme.typography.bodyMedium, color = LocalPilotColors.current.metadata)
          } else {
            if (current != null) SavedProfileEntry(current, true, state, connectionsOnly, actions) { signOutKey = current.key }
            var needsDivider = current != null
            for (profile in state.profiles) {
              if (profile.key == current?.key) continue
              if (needsDivider) AccountDivider()
              SavedProfileEntry(profile, false, state, connectionsOnly, actions) { signOutKey = profile.key }
              needsDivider = true
            }
          }
        }
      }
    }
    item(key = "actions") {
      AccountGroup {
        SettingToggle(stringResource(R.string.auto_reconnect), state.preferences.startupAutoLogin) {
          actions.changePreferences(state.preferences.copy(startupAutoLogin = it))
        }
        AccountDivider()
        AccountLink(stringResource(R.string.account_add_connection), R.drawable.ic_server,
          enabled = state.accountActionsEnabled, accent = true, chevron = false, open = actions.add)
        if (active || (!connectionsOnly && current != null)) {
          AccountDivider()
          AccountSessionActions(state, current, actions, showSignOut = !connectionsOnly) { signOutKey = it }
        }
      }
    }
  }
  state.profiles.firstOrNull { it.key == signOutKey }?.let { profile ->
    AccountSignOutDialog(profile, state.accountActionsEnabled, { signOutKey = null }) { deleteWatchlist ->
      signOutKey = null
      actions.signOut(profile.key, deleteWatchlist)
    }
  }
}

@Composable
internal fun CurrentAccount(state: AppUiState, actions: AccountActions) {
  var signOutKey by rememberSaveable { mutableStateOf<String?>(null) }
  val current = state.currentSavedConnection()
  val active = state.activeName != null
  LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
    item {
      AccountGroup {
        AccountIdentity(state, current)
        current?.url?.takeIf { it.isNotBlank() }?.let {
          AccountDivider()
          Text(it, Modifier.padding(horizontal = 16.dp, vertical = 12.dp), style = MaterialTheme.typography.bodyMedium,
            color = LocalPilotColors.current.metadata)
        }
      }
    }
    if (state.signOutCleanupPending) item(key = "sign-out-cleanup") {
      AccountCleanupNotice(R.string.sdk_sign_out_cleanup_pending, !state.loginBusy, actions.retryCleanup)
    } else if ((active && state.connectionHealth != ConnectionHealth.Connected) || (!active && current != null)) {
      item(key = "connection-check") { AccountConnectionStatus(state, current, actions) }
    }
    items(state.watchlistCleanupKeys, key = { "watchlist-cleanup:$it" }) { key ->
      AccountCleanupNotice(R.string.watchlist_cleanup_pending, !state.loginBusy) { actions.retryWatchlistCleanup(key) }
    }
    if (state.loginBusy) item(key = "operation") { AccountOperationProgress(state.preferences.reducedMotion) }
    item {
      AccountGroup {
        if (active || current != null) AccountSessionActions(state, current, actions) { signOutKey = it }
        else AccountLink(stringResource(R.string.account_add_connection), R.drawable.ic_server,
          enabled = state.accountActionsEnabled, accent = true, chevron = false, open = actions.add)
      }
    }
  }
  current?.takeIf { it.key == signOutKey }?.let { profile ->
    AccountSignOutDialog(profile, state.accountActionsEnabled, { signOutKey = null }) { deleteWatchlist ->
      signOutKey = null
      actions.signOut(profile.key, deleteWatchlist)
    }
  }
}

@Composable
private fun SavedProfileEntry(
  profile: ProfileUi,
  selected: Boolean,
  state: AppUiState,
  manage: Boolean,
  actions: AccountActions,
  signOut: () -> Unit,
) {
  val colors = MaterialTheme.colorScheme
  val palette = LocalPilotColors.current
  val health = state.connectionHealth
  val status = when {
    profile.active -> stringResource(if (health == ConnectionHealth.Connected) R.string.account_current_connection else health.label())
    selected -> stringResource(R.string.connection_disconnected)
    else -> profile.provider
  }
  Row(
    Modifier.fillMaxWidth().background(if (selected) colors.primaryContainer else palette.accountSurface)
      .selectable(selected, enabled = profile.active || state.accountActionsEnabled, role = Role.Button, onClick = {
        if (profile.active) actions.openPage(AccountPage.CurrentAccount) else actions.activate(profile.key)
      }).heightIn(min = 64.dp).padding(horizontal = 16.dp, vertical = 12.dp),
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(12.dp),
  ) {
    AccountAvatar(profile.name, 32.dp, selected)
    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
      Text(profile.server, style = MaterialTheme.typography.titleSmall, color = if (selected) colors.onPrimaryContainer else palette.body)
      Text(stringResource(R.string.account_connection_identity, profile.name, status), style = MaterialTheme.typography.bodySmall,
        color = if (selected && (!profile.active || health.failed)) colors.error else palette.metadata)
      if (manage && profile.url.isNotBlank()) Text(profile.url, style = MaterialTheme.typography.bodySmall, color = palette.metadata)
    }
    if (selected) PilotIcon(R.drawable.ic_check, modifier = Modifier.size(16.dp), tint = colors.secondary)
  }
  if (manage) {
    AccountDivider()
    AccountLink(stringResource(R.string.account_signout, profile.name), enabled = state.accountActionsEnabled,
      destructive = true, chevron = false, open = signOut)
  }
}

@Composable
private fun AccountIdentity(state: AppUiState, current: ProfileUi?, modifier: Modifier = Modifier, showChevron: Boolean = false) {
  val active = state.activeName != null
  val health = state.connectionHealth
  val name = state.activeName ?: current?.name
  val colors = MaterialTheme.colorScheme
  val metadata = LocalPilotColors.current.metadata
  val statusColor = if (!active || health.failed) colors.error else metadata
  Row(modifier.fillMaxWidth().padding(16.dp),
    horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
    AccountAvatar(name, 52.dp)
    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
      Text(name ?: stringResource(R.string.connection_disconnected), style = MaterialTheme.typography.sectionHeading)
      if (name == null) {
        Text(stringResource(R.string.not_connected), style = MaterialTheme.typography.bodySmall, color = metadata)
      } else Row(
        Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically,
      ) {
        Box(Modifier.size(6.dp).background(if (active && health == ConnectionHealth.Connected) colors.tertiary else statusColor, CircleShape))
        val status = stringResource(if (active) health.label() else R.string.connection_disconnected)
        Text(current?.let { stringResource(R.string.account_server_status, it.server, status) } ?: status,
          style = MaterialTheme.typography.bodySmall, color = statusColor)
      }
    }
    if (showChevron) PilotIcon(R.drawable.ic_chevron_right, modifier = Modifier.size(16.dp), tint = metadata)
  }
}

@Composable
private fun AccountAvatar(name: String?, size: Dp, selected: Boolean = false) {
  val colors = MaterialTheme.colorScheme
  Surface(Modifier.size(size).clearAndSetSemantics {}, shape = CircleShape,
    color = if (selected) colors.primary else colors.surfaceContainerHighest,
    contentColor = if (selected) colors.onPrimary else colors.onSurface) {
    Box(contentAlignment = Alignment.Center) {
      if (name.isNullOrEmpty()) PilotIcon(R.drawable.ic_server)
      else Text(remember(name) { String(Character.toChars(Character.toUpperCase(name.codePointAt(0)))) },
        style = if (size > 36.dp) MaterialTheme.typography.titleMedium else MaterialTheme.typography.labelSmall,
        maxLines = 1, softWrap = false)
    }
  }
}

@Composable
private fun AccountSessionActions(
  state: AppUiState,
  current: ProfileUi?,
  actions: AccountActions,
  showSignOut: Boolean = true,
  signOut: (String) -> Unit,
) {
  // A failed probe does not tear down the active session. Disconnect remains a distinct operation.
  val disconnect = state.activeName != null
  val enabled = state.accountActionsEnabled
  val signOutTarget = current?.takeIf { showSignOut }
  val disconnectRow: @Composable (Modifier) -> Unit = { modifier ->
    AccountLink(stringResource(R.string.disconnect), modifier = modifier,
      subtitle = if (current?.active == true) stringResource(R.string.account_disconnect_keeps_sign_in) else null,
      enabled = enabled, chevron = false, open = actions.disconnect)
  }
  if (disconnect && signOutTarget != null) {
    val fontScale = LocalDensity.current.fontScale.coerceAtLeast(1f)
    BoxWithConstraints(Modifier.fillMaxWidth()) {
      val title = stringResource(R.string.account_signout, signOutTarget.name)
      if (maxWidth >= 336.dp * fontScale) {
        Row(Modifier.height(IntrinsicSize.Min), verticalAlignment = Alignment.CenterVertically) {
          disconnectRow(Modifier.weight(1f).fillMaxHeight())
          VerticalDivider(Modifier.fillMaxHeight().padding(vertical = 8.dp), color = MaterialTheme.colorScheme.outlineVariant)
          AccountLink(title, modifier = Modifier.weight(1f).fillMaxHeight(), enabled = enabled,
            destructive = true, chevron = false, centered = true) { signOut(signOutTarget.key) }
        }
      } else Column {
        disconnectRow(Modifier)
        AccountDivider()
        AccountLink(title, enabled = enabled, destructive = true, chevron = false) { signOut(signOutTarget.key) }
      }
    }
  } else if (disconnect) disconnectRow(Modifier)
  else if (signOutTarget != null) AccountLink(stringResource(R.string.account_signout, signOutTarget.name), enabled = enabled,
    destructive = true, chevron = false) { signOut(signOutTarget.key) }
}

private val ConnectionHealth.failed: Boolean
  get() = this == ConnectionHealth.Failed || this == ConnectionHealth.AuthenticationRequired

private fun ConnectionHealth.label(): Int = when (this) {
  ConnectionHealth.Unchecked -> R.string.account_connection_check_unchecked
  ConnectionHealth.Checking -> R.string.account_connection_check_pending
  ConnectionHealth.Connected -> R.string.account_connected
  ConnectionHealth.Failed -> R.string.account_connection_check_failed
  ConnectionHealth.AuthenticationRequired -> R.string.account_connection_check_authentication
}

@Composable
private fun AccountConnectionStatus(state: AppUiState, current: ProfileUi?, actions: AccountActions) {
  val active = state.activeName != null
  val health = state.connectionHealth
  val checking = health == ConnectionHealth.Checking
  val failed = active && health.failed
  val colors = MaterialTheme.colorScheme
  val title = when {
    !active -> stringResource(R.string.connection_disconnected)
    health == ConnectionHealth.Failed && current != null -> stringResource(R.string.account_connection_check_failed_server, current.server)
    else -> stringResource(health.label())
  }
  val hint = when {
    !active -> R.string.account_connection_retry_saved_hint
    health == ConnectionHealth.AuthenticationRequired -> R.string.account_connection_check_authentication_hint
    health == ConnectionHealth.Failed -> R.string.account_connection_check_retry_hint
    else -> null
  }
  Surface(shape = MaterialTheme.shapes.medium, color = LocalPilotColors.current.accountSurface,
    border = BorderStroke(1.dp, if (failed) colors.error else colors.outlineVariant)) {
    Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
      Text(title, Modifier.semantics { heading(); liveRegion = LiveRegionMode.Polite }, style = MaterialTheme.typography.titleMedium)
      if (hint != null) Text(stringResource(hint), style = MaterialTheme.typography.bodyMedium, color = LocalPilotColors.current.metadata)
      if (checking) {
        if (!state.preferences.reducedMotion) LinearProgressIndicator(Modifier.fillMaxWidth())
      } else AccountPrimaryButton(
        stringResource(if (active && health == ConnectionHealth.Unchecked) R.string.account_connection_check_action else R.string.retry_connection),
        state.accountActionsEnabled,
      ) {
        if (active) actions.retryConnectionCheck() else current?.let { actions.activate(it.key) }
      }
    }
  }
}

@Composable
private fun AccountOperationProgress(reducedMotion: Boolean) {
  Column(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
    Text(stringResource(R.string.account_operation_pending), Modifier.semantics { liveRegion = LiveRegionMode.Polite },
      style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.metadata)
    if (!reducedMotion) LinearProgressIndicator(Modifier.fillMaxWidth())
  }
}

@Composable
private fun AccountCleanupNotice(message: Int, enabled: Boolean, retry: () -> Unit) {
  Surface(color = MaterialTheme.colorScheme.errorContainer, shape = MaterialTheme.shapes.medium) {
    Column(Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 8.dp)) {
      Text(stringResource(message), Modifier.semantics { liveRegion = LiveRegionMode.Polite }, style = MaterialTheme.typography.bodyMedium)
      TextButton(onClick = retry, enabled = enabled, modifier = Modifier.heightIn(min = 48.dp),
        colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.onErrorContainer),
        contentPadding = PaddingValues(0.dp)) { Text(stringResource(R.string.retry_cleanup)) }
    }
  }
}

@Composable
private fun AccountSignOutDialog(profile: ProfileUi, enabled: Boolean, dismiss: () -> Unit, confirm: (Boolean) -> Unit) {
  var deleteWatchlist by remember(profile.key) { mutableStateOf(false) }
  val colors = MaterialTheme.colorScheme
  val title = stringResource(R.string.account_signout, profile.name)
  val explanation: @Composable () -> Unit = {
    Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
      Text(profile.server, style = MaterialTheme.typography.titleSmall)
      if (profile.url.isNotBlank()) Text(profile.url, style = MaterialTheme.typography.bodySmall)
      Text(stringResource(R.string.sign_out_explanation))
      Row(
        Modifier.fillMaxWidth().toggleable(deleteWatchlist, enabled = enabled, role = Role.Checkbox, onValueChange = { deleteWatchlist = it })
          .heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
      ) {
        Checkbox(deleteWatchlist, null, enabled = enabled)
        Text(stringResource(R.string.forget_watchlist), Modifier.weight(1f))
      }
    }
  }
  val signOut: @Composable () -> Unit = {
    TextButton(onClick = { confirm(deleteWatchlist) }, enabled = enabled, modifier = Modifier.heightIn(min = 48.dp),
      colors = ButtonDefaults.textButtonColors(contentColor = colors.error)) { Text(stringResource(R.string.sign_out)) }
  }
  val cancel: @Composable () -> Unit = {
    TextButton(onClick = dismiss, modifier = Modifier.heightIn(min = 48.dp),
      colors = ButtonDefaults.textButtonColors(contentColor = colors.secondary)) { Text(stringResource(R.string.cancel)) }
  }
  if (isPhoneBrowseLayout()) PhoneBrowseSheet(title, dismiss) {
    Box(Modifier.weight(1f, fill = false).padding(horizontal = 20.dp)) { explanation() }
    FlowRow(Modifier.fillMaxWidth().padding(horizontal = 12.dp), horizontalArrangement = Arrangement.End) {
      cancel()
      signOut()
    }
  } else AlertDialog(
    onDismissRequest = dismiss,
    shape = MaterialTheme.shapes.large,
    title = { Text(title, style = MaterialTheme.typography.sectionHeading) },
    text = explanation, confirmButton = signOut, dismissButton = cancel,
  )
}
