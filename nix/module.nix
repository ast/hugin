# services.hugind: the engine as a system service on a machine with a
# receiver, for clients elsewhere on the network.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.services.hugind;
  authorizedKeys = pkgs.writeText "hugind-authorized-keys" (
    lib.concatMapStrings (line: line + "\n") cfg.authorizedKeys
  );
  socket = "/run/hugind/hugind.sock";
in
{
  options.services.hugind = {
    enable = lib.mkEnableOption "the Hugin SDR engine";

    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.hugind;
      defaultText = lib.literalExpression "pkgs.hugind";
      description = "The package with hugind (from this flake's overlay).";
    };

    device = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "airspy,lo=125000000";
      description = ''
        The receiver to open and start with: DRIVER or DRIVER,KEY=VALUE,...
        Without it the engine waits for a client to open one.
      '';
    };

    address = lib.mkOption {
      type = lib.types.str;
      default = "0.0.0.0";
      description = ''
        The address to listen on for clients on the network (QUIC). Only
        clients whose keys are in `authorizedKeys` are let in.
      '';
    };

    port = lib.mkOption {
      type = lib.types.port;
      default = 7373;
      description = "The port to listen on.";
    };

    interfaces = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [ "tailscale0" ];
      description = ''
        The interfaces on which the firewall lets clients in. With none,
        the port stays closed.
      '';
    };

    authorizedKeys = lib.mkOption {
      type = lib.types.listOf lib.types.singleLineStr;
      default = [ ];
      example = [
        "ed25519 jJjXXcAOKkW1orn53v+zrJ9x+d8niYtAeJtvU9bt6po albin@fractal"
        "ed25519 3q2+7wAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA guest listen"
      ];
      description = ''
        The keys of the clients let in from the network, as
        `hugin-ctl key show` prints them: `ed25519 BASE64 NAME`, with
        ` listen` after the name for one that may listen but not
        command. They are public keys: nothing here is secret. With
        none, nobody is let in from the network; a client that tries is
        told the line to add.
      '';
    };

    announce = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Whether to announce the engine by mDNS, so that clients find it by name.";
    };

    name = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The name to announce; the machine's name if not given.";
    };

    location = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "57.71,11.97";
      description = "Where the antenna is: LATITUDE,LONGITUDE or a Maidenhead locator.";
    };

    extraArgs = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Further arguments to hugind.";
    };
  };

  config = lib.mkIf cfg.enable {
    # Receivers are reached through the udev rules that give them to this
    # group (hardware.airspy, hardware.rtl-sdr and the like).
    users.groups.plugdev = { };
    users.groups.hugind = { };
    users.users.hugind = {
      isSystemUser = true;
      group = "hugind";
      extraGroups = [ "plugdev" ];
    };

    # hugin-ctl on the machine itself: `hugin-ctl -c unix:/run/hugind/hugind.sock`,
    # for members of the group hugind.
    environment.systemPackages = [ cfg.package ];

    networking.firewall.interfaces = lib.genAttrs cfg.interfaces (_: {
      # QUIC, and the mDNS queries the engine answers itself.
      allowedUDPPorts = [ cfg.port ] ++ lib.optional cfg.announce 5353;
    });

    systemd.services.hugind = {
      description = "Hugin SDR engine";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [ "network-online.target" ];

      # A receiver that is not plugged in is no reason to give up: try
      # again for as long as it takes.
      unitConfig.StartLimitIntervalSec = 0;

      serviceConfig = {
        ExecStart = lib.escapeShellArgs (
          lib.concatLists [
            [
              (lib.getExe cfg.package)
              "--listen"
              "unix:${socket}"
              "--listen"
              "quic:${cfg.address}:${toString cfg.port}"
              "--authorized-keys"
              authorizedKeys
            ]
            (lib.optionals (cfg.device != null) [
              "--device"
              cfg.device
            ])
            (lib.optional cfg.announce "--announce")
            (lib.optional (cfg.announce && cfg.name != null) cfg.name)
            (lib.optionals (cfg.location != null) [
              "--location"
              cfg.location
            ])
            cfg.extraArgs
          ]
        );
        User = "hugind";
        Group = "hugind";
        Restart = "on-failure";
        RestartSec = 5;
        SyslogIdentifier = "hugind";

        # The socket for clients on this machine; members of the group
        # hugind may use it.
        RuntimeDirectory = "hugind";
        RuntimeDirectoryMode = "0750";
        UMask = "0007";
        StateDirectory = "hugind";

        # The DSP threads should not wait behind a rebuild or a browser.
        Nice = -10;

        NoNewPrivileges = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectControlGroups = true;
        RestrictAddressFamilies = [
          "AF_UNIX"
          "AF_INET"
          "AF_INET6"
          # libusb listens for devices coming and going.
          "AF_NETLINK"
        ];
        RestrictNamespaces = true;
        LockPersonality = true;
        # USB receivers only.
        DevicePolicy = "closed";
        DeviceAllow = [ "char-usb_device rw" ];
      };
    };
  };
}
