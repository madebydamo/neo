{...}: {
  flake.modules.nixos.postfix-option = {
    config,
    lib,
    ...
  }:
    with lib;
    with {inherit (lib.neo) mkOption mkEnableOption;}; let
      domain = config.neo.services.swag.domain or null;
    in {
      options.neo.services.postfix = mkOption {
        type = types.submodule {
          options =
            {
              enabled = mkEnableOption "Postfix, one mail server that sends the emails of all your other servers" {rank = 0;};
              clients = mkOption {
                type = types.attrsOf (types.submodule {
                  options = {
                    password = lib.neo.mkSecretOption {
                      type = types.str;
                      description = "Password this server or app logs in with. Changing it stops its emails until you enter the new one there too.";
                      helper = lib.neo.helpers.randomToken;
                      rank = 0;
                      ui = lib.neo.ui.mkUi {label = "Password";};
                    };
                  };
                });
                default = {};
                description = "Servers and apps that may send emails through the relay, by name. Each logs in with its name, an @ and your domain (e.g. brugg@example.com), and its password.";
                rank = 10;
                ui = lib.neo.ui.mkUi {
                  label = "Allowed senders";
                  entryLabel = "Sender";
                };
              };
              senderDomains = lib.neo.mkInheritedOption {
                type = types.listOf types.str;
                from = "services.swag.domain";
                fromLabel = "Your domain";
                default = optional (domain != null && domain != "") domain;
                description = "Email domains the relay sends for, e.g. example.com. Emails from any other sender address are refused.";
                rank = 20;
                ui = lib.neo.ui.mkUi {label = "Sender domains";};
              };
              relayHost = mkOption {
                type = types.str;
                default = "";
                description = "Mail server the relay hands every email to, e.g. example-com.mail.protection.outlook.com for Microsoft 365. Empty: the relay delivers to each recipient's mail server itself.";
                rank = 30;
                ui = lib.neo.ui.mkUi {label = "Forward to mail server";};
              };
              relayPort = mkOption {
                type = types.port;
                default = 25;
                description = "Port of that mail server: 25 for a Microsoft 365 or Google Workspace connector, usually 587 when you log in.";
                rank = 40;
                ui = lib.neo.ui.mkUi {
                  label = "Forward port";
                  group = lib.neo.ui.groups.advanced;
                  visibleWhen = "relayHost";
                };
              };
              relayUsername = mkOption {
                type = types.str;
                default = "";
                description = "Login at that mail server. Empty when it accepts your server's address without a login, as a Microsoft 365 connector does.";
                rank = 50;
                ui = lib.neo.ui.mkUi {
                  label = "Forward login";
                  visibleWhen = "relayHost";
                };
              };
              relayPassword = lib.neo.mkSecretOption {
                type = types.str;
                default = "";
                description = "Password for that login.";
                rank = 60;
                ui = lib.neo.ui.mkUi {
                  label = "Forward password";
                  visibleWhen = "relayUsername";
                };
              };
            }
            // lib.neo.mkReverseProxyOptions {
              subdomain = "mail";
              auth.available = false;
            }
            // {
              ingress =
                (lib.neo.mkReverseProxyOptions {}).ingress
                // {
                  description = "Where servers may send emails from. Places not ticked cannot reach the mail port. Home network means this network, Tailscale and NetBird your own devices anywhere, Internet everyone.";
                };
            }
            // lib.neo.mkContainerDefinitions {
              postfix = "boky/postfix:v5.2.1";
            }
            // lib.neo.mkAppdata "${config.neo.core.volumes.appdata}/postfix"
            // lib.neo.mkServiceMeta {
              ownLogin = "One password per sender";
              category = "Network";
              license = {
                spdx = "MIT";
                url = "https://github.com/bokysan/docker-postfix/blob/master/LICENSE";
              };
              icon = ./icon.svg;
              tagline = "One mail sender for all your servers";
              description = ''
                Your other servers and apps hand their emails (login codes, password resets, alerts) to this one server, which sends them on.
                Your domain's mail settings then only need to trust this one server, not every server you add.
              '';
              notes = ''
                Postfix with SMTP AUTH on port 587. Senders must use STARTTLS; the relay uses the HTTPS certificate of mail.<your domain>, so that name must point at this server.
                Reachable from decides which places reach port 587, by the sender's address: for example only NetBird, so the port stays closed to the Internet. The Geo & IP filter does not apply to mail.
                In each app's mail settings use mail.<your domain>, port 587, STARTTLS, the login <name>@<your domain> and the password from Allowed senders.
                Put only this server's public address in your domain's SPF record (and in a Microsoft 365 inbound connector). With Internet ticked, run it on a server with its own public address, not behind a tunnel.
                Queued emails are kept in the appdata folder, so a restart loses none.
              '';
              projectUrl = "https://www.postfix.org/";
              githubUrl = "https://github.com/bokysan/docker-postfix";
              releaseUrl = "https://github.com/bokysan/docker-postfix/releases";
            }
            // lib.neo.mkSkillOptions {};
        };
        default = {};
        description = "Mail relay configuration";
      };
    };
}
