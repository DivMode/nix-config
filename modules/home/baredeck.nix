# BareDeck drives the Stream Deck MK.2 from T3 Code (DivMode/baredeck). This
# Mac runs it the way any user does: Homebrew installs it from the DivMode tap
# (modules/darwin/homebrew.nix), and the app does the rest from its deck file.
# It issues its own T3 Code token with T3 Code's CLI, writes it to
# `token_file`, and installs or removes its own login item to match
# `start_at_login` (BareDeck 0.5). With no `origin` it finds T3 Code from
# T3 Code's own runtime file (BareDeck 0.6). Nothing here builds it, starts it
# or connects it to T3 Code, so the owner uses the same paths as every other
# user.
#
# The deck is the commented baredeck.toml beside this module, in this checkout.
# ~/.config/baredeck/deck.toml links to it, so editing it in BareDeck's window
# or as text changes this repository, and the running deck shows every save at
# once. A save is an ordinary change here: commit it like any other.
{
  config,
  lib,
  local,
  ...
}:
let
  checkoutDeck =
    assert lib.assertMsg (
      local.projects ? nixconfig
    ) "baredeck: local.nix must set projects.nixconfig, the checkout the deck file links to";
    "${local.projects.nixconfig}/modules/home/baredeck.toml";
in
{
  # A link to baredeck.toml in the checkout rather than a store copy, so the
  # app can save it and the deck reloads it on its own. While another branch
  # is checked out there, the deck shows that branch's baredeck.toml.
  xdg.configFile."baredeck/deck.toml".source = config.lib.file.mkOutOfStoreSymlink checkoutDeck;
}
