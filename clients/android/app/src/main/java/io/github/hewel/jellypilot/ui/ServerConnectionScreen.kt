@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package io.github.hewel.jellypilot.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import io.github.hewel.jellypilot.R

/** A pushed two-step form. The caller retains the source page and removes app navigation. */
@Composable
internal fun ServerConnectionScreen(
  state: AppUiState,
  onBack: () -> Unit,
  onServerChange: (String) -> Unit,
  onUsernameChange: (String) -> Unit,
  onPasswordChange: (String) -> Unit,
  onRememberChange: (Boolean) -> Unit,
  onProviderChange: (Boolean) -> Unit,
  onConnect: () -> Unit,
  onSignIn: () -> Unit,
  onQuickConnect: () -> Unit,
  onManualContinue: () -> Unit,
  localNetworkBlocked: Boolean = false,
  onOpenAppSettings: () -> Unit = {},
) {
  val identity = state.loginIdentity?.takeIf { state.loginStep == LoginStep.Account }
  val accountStep = identity != null
  val keyboardOpen = WindowInsets.isImeVisible
  val addressFocus = remember { FocusRequester() }
  var returningToAddress by remember { mutableStateOf(false) }
  LaunchedEffect(accountStep, state.loginBusy) {
    if (accountStep) returningToAddress = true
    else if (returningToAddress && !state.loginBusy) {
      addressFocus.requestFocus()
      returningToAddress = false
    }
  }
  Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
    Box(Modifier.fillMaxSize().safeDrawingPadding().imePadding(), contentAlignment = Alignment.TopCenter) {
      Column(Modifier.widthIn(max = 512.dp).fillMaxSize()) {
        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 16.dp),
          verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
          IconButton(onClick = onBack, enabled = !state.loginCommitting, modifier = Modifier.size(48.dp)) {
            PilotIcon(R.drawable.ic_chevron_left, stringResource(R.string.back), tint = LocalPilotColors.current.metadata)
          }
          Text(stringResource(R.string.login_add_server), Modifier.weight(1f).semantics { heading() },
            style = MaterialTheme.typography.titleMedium)
          Text(stringResource(R.string.login_step, if (accountStep) 2 else 1),
            color = LocalPilotColors.current.metadata, style = MaterialTheme.typography.bodySmall)
        }
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
          val viewportHeight = maxHeight
          val scroll = key(accountStep) { rememberScrollState() }
          Column(Modifier.fillMaxWidth().verticalScroll(scroll).heightIn(min = viewportHeight)
            .padding(horizontal = 16.dp, vertical = if (keyboardOpen) 12.dp else 24.dp)) {
            Column(verticalArrangement = Arrangement.spacedBy(if (keyboardOpen) 16.dp else 24.dp)) {
              if (!accountStep || !keyboardOpen) Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(stringResource(if (accountStep) R.string.login_account_title else R.string.connect_server),
                  Modifier.semantics { heading() }, style = MaterialTheme.typography.headlineMedium)
                if (!accountStep) Text(stringResource(R.string.login_server_hint), color = LocalPilotColors.current.metadata,
                  style = MaterialTheme.typography.bodyMedium)
              }
              val settings = onOpenAppSettings.takeIf { localNetworkBlocked }
              if (identity == null) LoginServerStep(state, addressFocus, onServerChange, onConnect, onManualContinue, settings)
              else LoginAccountStep(state, identity, onBack, onUsernameChange, onPasswordChange, onRememberChange,
                onProviderChange, onSignIn, onQuickConnect, settings)
            }
            if (!keyboardOpen && state.activeName != null) {
              Spacer(Modifier.weight(1f))
              LoginHint(stringResource(R.string.login_preserves_account), Modifier.padding(top = 20.dp))
            }
          }
        }
      }
    }
  }
}

@Composable
private fun LoginServerStep(
  state: AppUiState, focus: FocusRequester, change: (String) -> Unit, connect: () -> Unit,
  continueManually: () -> Unit, openSettings: (() -> Unit)?,
) {
  val focusManager = LocalFocusManager.current
  val enabled = !state.loginBusy && state.loginServer.isNotBlank()
  val submit = { if (enabled) { focusManager.clearFocus(); connect() } }
  LoginField(state.loginServer, change, stringResource(R.string.server_url), Modifier.focusRequester(focus),
    enabled = !state.loginBusy, error = state.loginError.takeUnless { state.loginPublicInfoRestricted },
    placeholder = stringResource(R.string.server_hint), hint = stringResource(R.string.login_address_hint),
    keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go, onImeAction = submit)
  Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
    if (state.loginPublicInfoRestricted) state.loginError?.let { message ->
      Text(message, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, style = MaterialTheme.typography.bodyMedium)
    }
    AccountPrimaryButton(stringResource(when {
      state.loginBusy -> R.string.login_connecting
      state.loginError != null -> R.string.login_reconnect
      else -> R.string.connect_server
    }), enabled, state.loginBusy && !state.preferences.reducedMotion, onClick = submit)
    if (openSettings != null) LoginSecondaryAction(stringResource(R.string.open_app_settings), !state.loginBusy, openSettings)
    if (state.loginPublicInfoRestricted) LoginSecondaryAction(stringResource(R.string.login_manual_continue), !state.loginBusy) {
      focusManager.clearFocus()
      continueManually()
    }
    LoginHint(stringResource(R.string.login_address_help))
  }
}

private enum class LoginAttempt { Password, QuickConnect }

@Composable
private fun LoginAccountStep(
  state: AppUiState,
  identity: LoginServerUi,
  changeServer: () -> Unit,
  changeUsername: (String) -> Unit,
  changePassword: (String) -> Unit,
  changeRemember: (Boolean) -> Unit,
  changeProvider: (Boolean) -> Unit,
  signIn: () -> Unit,
  quickConnect: () -> Unit,
  openSettings: (() -> Unit)?,
) {
  val focusManager = LocalFocusManager.current
  val passwordFocus = remember { FocusRequester() }
  val passwordMask = remember { PasswordVisualTransformation() }
  var attempt by rememberSaveable(identity.address) { mutableStateOf<LoginAttempt?>(null) }
  var revealPassword by remember(identity.address) { mutableStateOf(false) }
  LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) { revealPassword = false }
  LaunchedEffect(state.loginBusy, state.loginError) {
    if (state.loginBusy || state.loginError != null) revealPassword = false
  }
  val canSignIn = !state.loginBusy && state.loginUsername.isNotBlank() && identity.providerSelected
  val canQuickConnect = identity.providerSelected && identity.jellyfin
  val usingQuickConnect = state.loginBusy && (attempt == LoginAttempt.QuickConnect || state.quickConnectCode != null)
  val showPassword = revealPassword && !state.loginBusy
  val credentialsError = state.loginError.takeIf { attempt == LoginAttempt.Password && !state.loginConnectionLost && openSettings == null }
  val submit = {
    if (canSignIn) {
      revealPassword = false
      attempt = LoginAttempt.Password
      focusManager.clearFocus()
      signIn()
    }
  }

  LoginServerIdentity(state, identity, changeServer)
  if (state.loginConnectionLost) state.loginError?.let { LoginError(it) }
  if (!identity.providerKnown) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
      Text(stringResource(R.string.login_choose_provider), style = MaterialTheme.typography.bodyMedium)
      FlowRow(Modifier.selectableGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp)) {
        FilterChip(identity.providerSelected && identity.jellyfin, { changeProvider(true) }, enabled = !state.loginBusy,
          modifier = Modifier.heightIn(min = 48.dp), label = { Text("Jellyfin") })
        FilterChip(identity.providerSelected && !identity.jellyfin, { changeProvider(false) }, enabled = !state.loginBusy,
          modifier = Modifier.heightIn(min = 48.dp), label = { Text("Emby") })
      }
    }
  }
  Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
    LoginField(state.loginUsername, changeUsername, stringResource(R.string.username), enabled = !state.loginBusy,
      contentType = ContentType.Username, imeAction = ImeAction.Next, onImeAction = { passwordFocus.requestFocus() })
    LoginField(state.loginPassword, changePassword, stringResource(R.string.password), Modifier.focusRequester(passwordFocus),
      enabled = !state.loginBusy, error = credentialsError, contentType = ContentType.Password,
      keyboardType = KeyboardType.Password, imeAction = ImeAction.Go, onImeAction = submit,
      visualTransformation = if (showPassword) VisualTransformation.None else passwordMask,
      trailing = {
        val description = stringResource(if (showPassword) R.string.login_hide_password_action else R.string.login_show_password_action)
        TextButton(onClick = { revealPassword = !showPassword }, enabled = !state.loginBusy,
          modifier = Modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp).semantics { contentDescription = description },
          contentPadding = PaddingValues(horizontal = 8.dp),
          colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.secondary)) {
          Text(stringResource(if (showPassword) R.string.login_hide_password else R.string.login_show_password),
            Modifier.clearAndSetSemantics {}, style = MaterialTheme.typography.bodySmall)
        }
      })
  }
  Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
    Row(
      Modifier.fillMaxWidth().toggleable(state.loginRemember, enabled = !state.loginBusy, role = Role.Checkbox, onValueChange = changeRemember)
        .heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
      Checkbox(state.loginRemember, null, enabled = !state.loginBusy)
      Text(stringResource(R.string.remember_account), Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
    }
    if (!state.loginConnectionLost && credentialsError == null) state.loginError?.let { LoginError(it) }
    AccountPrimaryButton(stringResource(if (state.loginBusy && !usingQuickConnect) R.string.login_signing_in else R.string.sign_in), canSignIn,
      state.loginBusy && !usingQuickConnect && !state.preferences.reducedMotion, onClick = submit)
    if (openSettings != null) LoginSecondaryAction(stringResource(R.string.open_app_settings), !state.loginBusy, openSettings)
    LoginHint(stringResource(R.string.login_account_help))
    if (canQuickConnect) LoginSecondaryAction(
      stringResource(if (usingQuickConnect) R.string.login_quick_connect_working else R.string.quick_connect), !state.loginBusy,
    ) {
      revealPassword = false
      attempt = LoginAttempt.QuickConnect
      focusManager.clearFocus()
      quickConnect()
    }
    state.quickConnectCode?.let { code ->
      Text(code, Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite },
        style = MaterialTheme.typography.headlineLarge, textAlign = TextAlign.Center)
      LoginHint(stringResource(R.string.quick_connect_explanation))
    }
  }
}

@Composable
private fun LoginServerIdentity(state: AppUiState, identity: LoginServerUi, changeServer: () -> Unit) {
  val metadata = LocalPilotColors.current.metadata
  val statusColor = when {
    state.loginConnectionLost -> MaterialTheme.colorScheme.error
    state.loginPublicInfoRestricted -> metadata
    else -> MaterialTheme.colorScheme.tertiary
  }
  val status = stringResource(when {
    state.loginConnectionLost -> R.string.connection_disconnected
    state.loginPublicInfoRestricted -> R.string.login_server_unverified
    else -> R.string.login_connected
  })
  val server = identity.name?.takeIf { it.isNotBlank() } ?: if (identity.providerKnown) {
    if (identity.jellyfin) "Jellyfin" else "Emby"
  } else null
  Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
      Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
          if (server != null) Text(server, Modifier.align(Alignment.CenterVertically), style = MaterialTheme.typography.titleSmall)
          Row(Modifier.align(Alignment.CenterVertically), horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(5.dp).background(statusColor, CircleShape))
            Text(status, color = statusColor, style = MaterialTheme.typography.bodySmall)
          }
        }
        Text(identity.address, color = metadata, style = MaterialTheme.typography.bodySmall)
      }
      val description = stringResource(R.string.login_change_server_action)
      TextButton(onClick = changeServer, enabled = !state.loginCommitting,
        modifier = Modifier.heightIn(min = 48.dp).semantics { contentDescription = description },
        contentPadding = PaddingValues(horizontal = 8.dp),
        colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.secondary)) {
        Text(stringResource(R.string.login_change_server), Modifier.clearAndSetSemantics {})
      }
    }
    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
  }
}

@Composable
private fun LoginSecondaryAction(label: String, enabled: Boolean, onClick: () -> Unit) {
  OutlinedButton(onClick, enabled = enabled, modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
    shape = MaterialTheme.shapes.medium, colors = ButtonDefaults.outlinedButtonColors(contentColor = MaterialTheme.colorScheme.secondary)) {
    Text(label, textAlign = TextAlign.Center)
  }
}

@Composable
private fun LoginHint(text: String, modifier: Modifier = Modifier) {
  Text(text, modifier.fillMaxWidth(), color = LocalPilotColors.current.metadata,
    style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center)
}

@Composable
private fun LoginError(message: String) {
  Text(message, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = MaterialTheme.colorScheme.error,
    style = MaterialTheme.typography.bodyMedium)
}

@Composable
private fun LoginField(
  value: String,
  change: (String) -> Unit,
  label: String,
  modifier: Modifier = Modifier,
  enabled: Boolean,
  error: String? = null,
  hint: String? = null,
  placeholder: String? = null,
  contentType: ContentType? = null,
  keyboardType: KeyboardType = KeyboardType.Text,
  imeAction: ImeAction,
  onImeAction: () -> Unit,
  visualTransformation: VisualTransformation = VisualTransformation.None,
  trailing: (@Composable () -> Unit)? = null,
) {
  val interaction = remember { MutableInteractionSource() }
  val focused by interaction.collectIsFocusedAsState()
  val palette = LocalPilotColors.current
  val colors = MaterialTheme.colorScheme
  val shape = MaterialTheme.shapes.medium
  val border = when { error != null -> colors.error; focused -> colors.primary; else -> palette.metadata }
  Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
    Text(label, Modifier.clearAndSetSemantics {}, style = MaterialTheme.typography.labelLarge, color = palette.body)
    Row(Modifier.fillMaxWidth().background(colors.surfaceContainerLow, shape)
      .border(if (focused) 2.dp else 1.dp, border, shape).padding(end = if (trailing == null) 0.dp else 4.dp),
      verticalAlignment = Alignment.CenterVertically) {
      BasicTextField(value, change, modifier.weight(1f).heightIn(min = 52.dp).semantics {
        contentDescription = label
        if (error != null) error(error)
        if (contentType != null) this.contentType = contentType
        if (keyboardType == KeyboardType.Password) password()
      }, enabled = enabled, singleLine = true, textStyle = MaterialTheme.typography.bodyLarge.copy(color = colors.onSurface),
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = keyboardType, imeAction = imeAction),
        keyboardActions = KeyboardActions(onGo = { onImeAction() }, onNext = { onImeAction() }),
        visualTransformation = visualTransformation, interactionSource = interaction, cursorBrush = SolidColor(colors.primary),
        decorationBox = { input ->
          Box(Modifier.fillMaxWidth().padding(start = 14.dp, end = if (trailing == null) 14.dp else 6.dp, top = 10.dp, bottom = 10.dp),
            contentAlignment = Alignment.CenterStart) {
            if (value.isEmpty() && placeholder != null) Text(placeholder, Modifier.clearAndSetSemantics {},
              color = palette.metadata, style = MaterialTheme.typography.bodyLarge, maxLines = 1, softWrap = false)
            input()
          }
        })
      trailing?.invoke()
    }
    if (error != null) LoginError(error)
    else if (hint != null) Text(hint, color = palette.metadata, style = MaterialTheme.typography.bodySmall)
  }
}
