// Password and fingerprint authentication through PAM.
//
// The PAM stacks are files in this config's own pam.d/ (Nix writes them),
// because home-manager cannot install services into /etc/pam.d:
//
//   pam.d/password     pam_unix (no faillock, no nullok; see nix/lock.nix),
//                      plus pam_gnome_keyring when enabled, so typing the
//                      password also unlocks the login keyring.
//   pam.d/fingerprint  pam_fprintd, only when LockConfig.fingerprint is set.
//
// A fingerprint cannot unlock the login keyring, so while the keyring is
// locked only the password is accepted (`passwordRequired`, set by
// strata-lockd over IPC). Each lock starts that way until told otherwise.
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

    // An authenticated unlock is under way (shell.qml's UnlockSequence):
    // keys are ignored and no conversation starts. Going false while still
    // active means the unlock was called off (a lock request, a suspend):
    // the rest of this lock is password-only, whatever strata-lockd says
    // about the keyring, until the next lock.
    property bool held: false
    property bool passwordOnly: false

    signal authenticated

    // What has been typed so far. Never shown, only counted.
    property string buffer: ""
    // The password being checked, held only until PAM asks for it.
    property string pending: ""

    property string message: ""
    property bool messageIsError: false
    readonly property bool checking: password.active

    // Only the password may unlock: the login keyring is locked, and a
    // fingerprint cannot unlock it. Reset to LockConfig.keyring at every lock
    // (assume locked) and cleared by strata-lockd once it has checked the
    // keyring, so a fingerprint is never taken before that check.
    property bool passwordRequired: LockConfig.keyring
    // strata-lockd has reported on the keyring during this lock. Until it
    // has, passwordRequired is only an assumption, and the UI does not
    // announce it (it would flash at every lock while the check runs).
    property bool passwordRequiredKnown: false

    function setPasswordRequired(required: bool): void {
        passwordRequired = required || passwordOnly;
        if (active)
            passwordRequiredKnown = true;
    }

    // Fingerprint is configured but turned away because the keyring is
    // known to be locked: what the lock screen tells the user.
    readonly property bool fingerprintBlocked: LockConfig.fingerprint && passwordRequired && passwordRequiredKnown && !passwordOnly
    readonly property bool fingerprintAllowed: LockConfig.fingerprint && !passwordRequired
    readonly property bool fingerprintAvailable: fingerprintAllowed && fingerprint.active

    onPasswordRequiredChanged: {
        if (passwordRequired) {
            fingerprint.abort();
            fingerprintRetry.stop();
            // A leftover fprintd prompt ("Place your finger…") would contradict
            // the password-only hint; errors stay.
            if (!messageIsError)
                message = "";
        } else if (active && !held && LockConfig.fingerprint && !fingerprint.active) {
            // A build without fingerprint has no pam.d/fingerprint to start.
            // LockConfig.fingerprint, not fingerprintAllowed: that binding
            // may not have caught up with passwordRequired in this handler.
            fingerprintRetry.errors = 0;
            fingerprint.start();
        }
    }

    function handleKey(event): void {
        if (!active || held)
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
        if (!active || held || password.active || buffer.length === 0)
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

    onHeldChanged: {
        if (held) {
            password.abort();
            fingerprint.abort();
            fingerprintRetry.stop();
            buffer = "";
            pending = "";
        } else if (active) {
            // The unlock was called off: back to waiting for an attempt,
            // with the password only.
            passwordOnly = true;
            passwordRequired = true;
        }
    }

    onActiveChanged: {
        // Before anything starts: each lock waits to hear the keyring is
        // unlocked before it takes a fingerprint.
        if (active) {
            passwordOnly = false;
            passwordRequired = LockConfig.keyring;
            passwordRequiredKnown = false;
        }
        reset();
        if (active && fingerprintAllowed)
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

        // When the current scan started. pam_fprintd reports its own scan
        // timeout (30 s with nobody touching the reader) as an error too;
        // only quick errors mean "no reader / no fprintd", so only those
        // count towards giving up. Otherwise fingerprint unlock would stop
        // a few minutes into every lock.
        property real startedAt: 0

        onActiveChanged: {
            if (active)
                startedAt = Date.now();
        }

        onCompleted: result => {
            if (result === PamResult.Success) {
                // Aborting on passwordRequired disconnects the conversation,
                // so this should not happen; if a match still lands after
                // the keyring was found locked, it does not count.
                if (root.passwordRequired)
                    return;
                root.succeed();
                return;
            }
            if (result === PamResult.Error) {
                if (Date.now() - startedAt < 10000)
                    fingerprintRetry.errors++;
                else
                    fingerprintRetry.errors = 0;
            } else
                root.showError("Fingerprint not recognised");
            fingerprintRetry.schedule();
        }
    }

    // pam_fprintd runs one scan per conversation (max-tries=1), so the
    // conversation is restarted after each miss and after each scan timeout.
    // Quick errors (no reader, fprintd not running, no enrolled finger) back
    // off and stop after a few, so a machine without a reader is not polled
    // forever.
    Timer {
        id: fingerprintRetry

        property int errors: 0
        readonly property int maxErrors: 5

        function schedule(): void {
            if (!root.active || root.held || !root.fingerprintAllowed || errors >= maxErrors)
                return;
            interval = errors > 0 ? 2000 : 500;
            restart();
        }

        function wake(): void {
            if (!root.fingerprintAllowed || fingerprint.active || running || errors < maxErrors)
                return;
            errors = 0;
            schedule();
        }

        onTriggered: {
            if (root.active && !root.held && root.fingerprintAllowed && !fingerprint.active)
                fingerprint.start();
        }
    }
}
