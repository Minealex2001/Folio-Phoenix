package app.folio

import android.app.Activity
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import androidx.credentials.CreatePublicKeyCredentialRequest
import androidx.credentials.CreatePublicKeyCredentialResponse
import androidx.credentials.CredentialManager
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetPublicKeyCredentialOption
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.CreateCredentialCancellationException
import androidx.credentials.exceptions.GetCredentialCancellationException
import androidx.credentials.exceptions.NoCredentialException
import androidx.credentials.exceptions.domerrors.InvalidStateError
import androidx.credentials.exceptions.publickeycredential.CreatePublicKeyCredentialDomException
import app.folio.core.PasskeyDialog
import app.folio.core.PasskeySaid
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import java.security.MessageDigest

/** The SHA-256 of the certificate this app is signed with: a server says which ones may use its passkeys. */
fun certificate(c: Context): ByteArray? = runCatching {
    val signed = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) c.packageManager.getPackageInfo(c.packageName, PackageManager.PackageInfoFlags.of(PackageManager.GET_SIGNING_CERTIFICATES.toLong()))
    else @Suppress("DEPRECATION") c.packageManager.getPackageInfo(c.packageName, PackageManager.GET_SIGNING_CERTIFICATES)
    val all = signed.signingInfo!!.run { if (hasMultipleSigners()) apkContentsSigners else signingCertificateHistory }
    MessageDigest.getInstance("SHA-256").digest(all.last().toByteArray())
}.getOrNull()

/**
 * Android's own dialog for passkeys, over [screen]. It is asked for from the thread of the core, which waits.
 * https://developer.android.com/identity/passkeys
 */
class Passkeys(private val screen: Activity) : PasskeyDialog {
    private val manager = CredentialManager.create(screen)

    override fun create(options: String): PasskeySaid = said {
        val r = manager.createCredential(screen, CreatePublicKeyCredentialRequest(options))
        (r as? CreatePublicKeyCredentialResponse)?.registrationResponseJson
    }

    override fun get(options: String): PasskeySaid = said {
        val r = manager.getCredential(screen, GetCredentialRequest(listOf(GetPublicKeyCredentialOption(options))))
        (r.credential as? PublicKeyCredential)?.authenticationResponseJson
    }

    private fun said(ask: suspend () -> String?): PasskeySaid = try {
        runBlocking(Dispatchers.Main) { ask() }?.let { PasskeySaid.Answer(it) } ?: PasskeySaid.Failed("another kind of credential")
    } catch (_: CreateCredentialCancellationException) {
        PasskeySaid.Cancelled
    } catch (_: GetCredentialCancellationException) {
        PasskeySaid.Cancelled
    } catch (_: NoCredentialException) {
        PasskeySaid.Cancelled
    } catch (e: CreatePublicKeyCredentialDomException) {
        if (e.domError is InvalidStateError) PasskeySaid.Already else PasskeySaid.Failed(e.type)
    } catch (e: Exception) {
        // Only its kind: the message may say whose it is.
        PasskeySaid.Failed(e.javaClass.simpleName)
    }
}
