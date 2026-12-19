// Password and fingerprint authentication through PAM.
//
// The PAM stacks are files in this config's own pam.d/ (Nix writes them),
// because home-manager cannot install services into /etc/pam.d:
//
//   pam.d/password     pam_unix behind pam_faillock, plus pam_gnome_keyring
//                      when enabled, so typing the password also unlocks the
//                      login keyring.
//   pam.d/fingerprint  pam_fprintd, only when LockConfig.fingerprint is set.
//
// `authenticated` is emitted for PamResult.Success and for nothing else.
// Every other outcome (wrong password, PAM error, fprintd missing, a PAM
// subprocess crash, which Quickshell reports as an error) leaves the screen
// locked. PamResult.Success is 0, so results are only ever compared with ===.
import Quickshell
import Quickshell.Services.Pam
import QtQuick

Scope {
    id: root

    // True while the session is locked. Going false aborts every conversation
    // and forgets what was typed.
    property bool active: false

    signal authenticated

    // What has been typed so far. Never shown, only counted.
    property string buffer: ""
    // The password being checked, held only until PAM asks for it.
    property string pending: ""

    property string message: ""
    property bool messageIsError: false
    readonly property bool checking: password.active

    readonly property bool fingerprintAvailable: LockConfig.fingerprint && fingerprint.active

    function handleKey(event): void {
        if (!active)
            return;

        if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
            submit();
        } else if (event.key === Qt.Key_Escape) {
            buffer = "";
        } else if (event.key === Qt.Key_Backspace) {
            if (event.modifiers & Qt.ControlModifier)
                buffer = "";
            else
                buffer = buffer.slice(0, -1);
        } else if (event.key === Qt.Key_U && (event.modifiers & Qt.ControlModifier)) {
            buffer = "";
        } else if (event.text.length > 0 && !/[\x00-\x1F\x7F-\x9F]/.test(event.text)) {
            buffer += event.text;
            // A new attempt has started; the last one's error is stale.
            if (messageIsError)
                message = "";
        }

        // Fingerprint gives up after repeated errors (no reader, no fprintd);
        // touching the keyboard is a cheap moment to try again.
        fingerprintRetry.wake();
    }

    function submit(): void {
        if (password.active || buffer.length === 0)
            return;
        pending = buffer;
        buffer = "";
        message = "";
        if (!password.start()) {
            pending = "";
            showError("Could not start authentication");
        }
    }

    function showError(text: string): void {
        message = text;
        messageIsError = true;
    }

    function reset(): void {
        password.abort();
        fingerprint.abort();
        fingerprintRetry.stop();
        fingerprintRetry.errors = 0;
        buffer = "";
        pending = "";
        message = "";
        messageIsError = false;
    }

    function succeed(): void {
        // Abort the other method first so a late result from it cannot
        // matter, then report.
        password.abort();
        fingerprint.abort();
        root.authenticated();
    }

    onActiveChanged: {
        reset();
        if (active && LockConfig.fingerprint)
            fingerprint.start();
    }

    PamContext {
        id: password

        config: "password"
        configDirectory: Quickshell.shellPath("pam.d")

        onResponseRequiredChanged: {
            if (!responseRequired)
                return;
            // pam_unix asks once. If a module asks again there is nothing
            // more to give it; an empty answer fails the attempt.
            respond(root.pending);
            root.pending = "";
        }

        onPamMessage: {
            if (!responseRequired && message.length > 0) {
                root.message = message;
                root.messageIsError = messageIsError;
            }
        }

        onCompleted: result => {
            root.pending = "";
            if (result === PamResult.Success) {
                root.succeed();
                return;
            }
            if (result === PamResult.Failed)
                root.showError("Wrong password");
            else if (result === PamResult.MaxTries)
                root.showError("Too many attempts");
            else
                root.showError("Authentication error");
        }
    }

    PamContext {
        id: fingerprint

        config: "fingerprint"
        configDirectory: Quickshell.shellPath("pam.d")

        onPamMessage: {
            if (message.length > 0 && !password.active) {
                root.message = message;
                root.messageIsError = messageIsError;
            }
        }

        onCompleted: result => {
            if (result === PamResult.Success) {
                root.succeed();
                return;
            }
            if (result === PamResult.Error)
                fingerprintRetry.errors++;
            else
                root.showError("Fingerprint not recognised");
            fingerprintRetry.schedule();
        }
    }

    // pam_fprintd runs one scan per conversation (max-tries=1), so the
    // conversation is restarted after each miss. Errors (no reader, fprintd
    // not running, no enrolled finger, the scan timing out) back off and stop
    // after a few, so a machine without a reader is not polled forever.
    Timer {
        id: fingerprintRetry

        property int errors: 0
        readonly property int maxErrors: 5

        function schedule(): void {
            if (!root.active || errors >= maxErrors)
                return;
            interval = errors > 0 ? 2000 : 500;
            restart();
        }

        function wake(): void {
            if (!LockConfig.fingerprint || fingerprint.active || running || errors < maxErrors)
                return;
            errors = 0;
            schedule();
        }

        onTriggered: {
            if (root.active && !fingerprint.active)
                fingerprint.start();
        }
    }
}
