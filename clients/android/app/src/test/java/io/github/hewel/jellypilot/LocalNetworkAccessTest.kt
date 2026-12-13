package io.github.hewel.jellypilot

import android.app.Application
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hewel.jellypilot.ui.*
import java.net.InetAddress
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class, qualifiers = "w390dp-h844dp")
class LocalNetworkSettingsTest {
  @get:Rule val compose = createComposeRule()

  @Test fun settingsIsActionableOnBothLoginStepsOnlyWhenBlocked() {
    val context = InstrumentationRegistry.getInstrumentation().targetContext
    assertTrue(context.hasLocalNetworkPermission())
    val settings = context.getString(R.string.open_app_settings)
    val message = context.getString(R.string.local_network_permission_required)
    val state = mutableStateOf(AppUiState(loginServer = "nas"))
    var opens = 0
    compose.setContent {
      PilotTheme {
        ServerConnectionScreen(state.value, {}, {}, {}, {}, {}, {}, {}, {}, {}, {},
          localNetworkBlocked = state.value.localNetworkPermissionBlocked, onOpenAppSettings = { opens++ })
      }
    }
    compose.onNodeWithText(settings).assertDoesNotExist()
    for (step in listOf(LoginStep.Server, LoginStep.Account)) {
      compose.runOnIdle {
        state.value = state.value.copy(loginStep = step, loginIdentity = LoginServerUi("NAS", "nas", true),
          loginError = message, localNetworkPermissionBlocked = true)
      }
      compose.onNodeWithText(message).assertExists()
      compose.onNodeWithText(settings).performScrollTo().performClick()
    }
    compose.runOnIdle { assertEquals(2, opens) }
  }
}

class LocalNetworkAccessTest {
  private fun checkAddresses(local: Boolean, vararg literals: String) {
    for (literal in literals) {
      assertEquals(literal, local, isLocalInetAddress(InetAddress.getByName(literal)))
      val host = if (':' in literal) "[$literal]" else literal
      assertEquals(host, local, isLocalNetworkHostString(host))
      assertEquals(host, local, isLocalNetworkHostString("http://$host:8096/jellyfin/"))
    }
  }

  @Test fun privateAndSharedIpv4Boundaries() {
    checkAddresses(true, "10.0.0.5", "172.16.0.1", "172.31.255.254", "192.168.1.10", "127.0.0.1",
      "169.254.1.1", "100.64.0.1", "100.127.255.254")
    checkAddresses(false, "172.15.255.255", "172.32.0.1", "100.63.255.255", "100.128.0.1", "8.8.8.8")
  }

  @Test fun ipv6ScopesAndMappedAddresses() {
    checkAddresses(true, "::1", "fe80::1", "febf::1", "fd12:3456::1", "fc00::1", "::ffff:10.0.0.5")
    checkAddresses(false, "2001:4860:4860::8888", "::ffff:8.8.8.8", "fe7f::1", "fbff::1")
    assertTrue(isLocalNetworkHostString("[fe80::1%wlan0]:8096"))
    assertTrue(isLocalNetworkHostString("https://[FE80::1%25wlan0]/media"))
  }

  @Test fun recognizesOnlyLocalHostNames() {
    for (raw in listOf("localhost", "app.localhost", "nas", "jellyfin", "jellyfin.local", "emby.lan", "box.home",
      "media.home.arpa", "nas.internal", "10.0.0.5:8096", " HTTPS://NAS.LOCAL.:8920/Emby/ ")) {
      assertTrue(raw, isLocalNetworkHostString(raw))
    }
    for (raw in listOf("demo.jellyfin.org", "media.example.com", "https://example.com/nas.local", "nas.local.net",
      "", "  ", "http://", "http:///nas", ":8096", "bad host", "[::1", "nas:bad", "10.0.0.999", "123")) {
      assertFalse(raw, isLocalNetworkHostString(raw))
    }
  }
}
