pub const INVALID_PUBLIC_KEY: &str = "Public key must be 64 hexadecimal characters";
pub const MACHINE_ALREADY_CONFIGURED: &str = "Machine is already configured";
pub const MACHINE_NOT_CONFIGURED: &str = "Machine is not configured";
pub const MACHINE_IS_LOCAL: &str = "The local machine cannot be added as a remote machine";
pub const MACHINE_IDENTITY_CHANGED: &str =
    "The configured machine identity changed; remove the machine before importing again";
pub const PEER_SOCKET_UNAVAILABLE: &str = "The local Hub did not report a peer socket";
pub const MACHINE_SSH_FAILED: &str = "Could not read the remote machine's Hub identity over SSH";
pub const MACHINE_REMOTE_GRANT_FAILED: &str =
    "Could not establish control access on the remote machine";
pub const MACHINE_OLDER_PROVIDER_HINT: &str = "the remote machine may run an older Yolo release; both machines need the same or a newer release";
pub const MACHINE_INVALID_RESPONSE: &str = "The remote machine's Hub identity response is invalid";
pub const REMOTE_YOLO_DEFAULT: &str = "yolo";
pub const INVALID_MACHINE_DIAL: &str = "Pass --ssh and --remote-socket together, or neither";
pub const HUB_CONFIGURATION_READ_FAILED: &str = "Could not read the Hub configuration";
pub const HUB_CONFIGURATION_WRITE_FAILED: &str = "Could not change the Hub configuration";
pub const MACHINE_LIST_HEADER: &str = "MACHINE\tHUB\tSOCKET\tRELATION\tEXPORTS TO";
pub const MACHINE_LIST_EMPTY: &str =
    "No machines configured. Observe one with `yolo machine observe <user@host>`.";
pub const MACHINE_CONSUMERS_HEADER: &str = "HUB\tLINKS\tCONNECTED_MS";
pub const MACHINE_CONSUMERS_EMPTY: &str = "No machines are importing from this machine.";
pub const UNEXPECTED_REPLY: &str = "Hub returned an unexpected consumers reply";
pub const MACHINE_LIST_LEGEND: &str = "RELATION: imports remote catalogue or pins identity; EXPORTS TO: origins this machine shares with the peer; remote control rights are reported by route capabilities";
pub const IMPORT_ONE_WAY: &str =
    "observe-only import; remote shell and agent control require explicit export policy";
pub const PUBLIC_KEY_FIELD: &str = "public_key";
pub const HUB_ID_FIELD: &str = "hub_id";
pub const SSH_PROGRAM: &str = "ssh";
pub const CONNECTION_GROUP: &str = "connection";
pub const SOCKET_ARGUMENT: &str = "socket";
pub const ENDPOINT_ARGUMENT: &str = "endpoint";
pub const HUB_ARGUMENT: &str = "hub";
pub const DELEGATED_CONTROL_CONFLICT: &str = "The existing export delegates rights to other machines. Review its control rights and forwarding depth on the remote machine.";
pub const LEGACY_CONTROL_PENDING: &str = "Waiting for a direct control route. If the provider needs to grant more rights, update its Yolo CLI or configure the export in its machine manager.";
pub const LOCAL_CONTROL_PROBE_UNSUPPORTED: &str = "The running local Hub needs an update to verify the direct control route.";
pub const GRANT_PROVIDER_CHANGED: &str = "The remote Hub identity changed after discovery. Retry machine connect.";
pub const SSH_OPERATION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
pub const ROUTE_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);
