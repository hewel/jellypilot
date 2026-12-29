package io.github.hewel.jellypilot.ui

import androidx.compose.runtime.Composable
import io.github.hewel.jellypilot.AppViewModel

@Composable
internal fun AppRoot(model: AppViewModel, playerContent: @Composable () -> Unit) {
  PilotApp(model, playerContent)
}
