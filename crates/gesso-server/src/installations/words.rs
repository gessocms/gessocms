//! What people read when another installation cannot be added or reached.

pub(super) const NAME: &str = "Give it a name of at most 64 characters.";
pub(super) const ADDRESS: &str =
    "Enter the address of its editor, starting with https://, such as https://cms.example.com.";
pub(super) const OWN: &str = "This is the address of this installation.";
pub(super) const THERE: &str = "It is in the list already, or the list is full.";
pub(super) const KEY: &str =
    "This is not an API key of Gesso. Make one there, under Settings, then API keys.";
pub(super) const KEY_REFUSED: &str =
    "The other installation does not accept this key. Make a new one there.";
pub(super) const KEY_MORE: &str =
    "This key may do more than is needed. Make one there that can only read the menu, old addresses and the state of the site.";
pub(super) const LOCAL: &str =
    "This address is on a private network. Start Gesso with --allow-local-sso to use it.";
pub(super) const SILENT: &str = "Nothing answered at this address.";
pub(super) const LATE: &str = "It did not answer in time.";
pub(super) const OTHER: &str = "Something else answered at this address, or an older Gesso.";
pub(super) const SEALED: &str =
    "The saved key cannot be read with the secret of this server. Enter it again.";

pub(super) const NOT_ASKED: &str =
    "This request is incomplete. Go back to the other website and start again.";
pub(super) const UNKNOWN: &str =
    "Nobody signs in there from here. Ask an owner of this site to turn it on under Other sites.";
pub(super) const NOT_LISTED: &str =
    "You are not among the people who may sign in there. Ask an owner of this site.";
pub(super) const SUPPORT: &str = "Somebody who visits to help cannot sign in elsewhere from here.";
pub(super) const AGAIN: &str =
    "The other website wants to be sure that it is you. Sign out here, sign in again with a passkey or a second step, and then start there again.";
