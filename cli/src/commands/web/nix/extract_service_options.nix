{
  neoFlake,
  service ? null,
  section ? null,
}: let
  inherit (import ./extract_lib.nix {inherit neoFlake;}) nixos neoConfig tryOr isOption pubNames splitPath;
  servicesOpt = nixos.options.neo.services or {};
  # Sections under neo.core.*; the aggregate "core" pane is neo.core itself.
  coreSections = ["ssh" "volumes" "timeZone" "uid" "gid" "hostname" "hashedLinuxPassword" "plugins"];
  neoAt = tree: s:
    if builtins.elem s coreSections
    then tree.core.${s} or {}
    else tree.${s} or {};
  root =
    if service != null
    then servicesOpt.${service} or {}
    else if section != null
    then neoAt (nixos.options.neo or {}) section
    else {};
  # Best-effort: the schema must still extract when some values are unreadable here.
  configServices = tryOr {} (nixos.config.neo.services or {});
  configRoot = tryOr {} (
    if service != null
    then configServices.${service} or {}
    else if section != null
    then neoAt (nixos.config.neo or {}) section
    else {}
  );

  # Ranks compete only among siblings; a plain attrset group without its own rank takes its
  # descendants' minimum (band table: nix/lib/option.nix).
  optAttr = cond: name: value:
    if cond
    then {${name} = value;}
    else {};

  # Zero-pad ranks so string lexicographic order matches numeric order.
  padRank = n: let
    s = toString n;
    len = builtins.stringLength s;
  in
    if len >= 8
    then s
    else (builtins.substring 0 (8 - len) "00000000") + s;

  optionRank = o:
    if isOption o
    then tryOr null (o.rank or null)
    else null;

  optionReadOnly = o:
    if isOption o
    then tryOr false (o.readOnly or false)
    else false;

  minDescendantRank = o: let
    collect = x:
      if !(builtins.isAttrs x)
      then []
      else if isOption x
      then let
        internal = tryOr false (x.internal or false);
        r = tryOr null (x.rank or null);
      in
        if internal
        then []
        else if r != null
        then [r]
        else []
      else builtins.concatLists (map (k: collect x.${k}) (pubNames x));
    ranks = collect o;
  in
    if ranks == []
    then null
    else
      builtins.foldl' (
        a: b:
          if a < b
          then a
          else b
      ) (builtins.head ranks) (builtins.tail ranks);

  siblingRank = o:
    if isOption o
    then optionRank o
    else if builtins.isAttrs o
    then minDescendantRank o
    else null;

  # Band 0 = ranked; band 1 = unranked (enabled, normal, readOnly).
  siblingSortKey = name: child: let
    rank = siblingRank child;
    ro = optionReadOnly child;
  in
    if rank != null
    then "0\u0000" + padRank rank + "\u0000" + name
    else if name == "enabled"
    then "1\u0000" + "0\u0000" + name
    else if ro
    then "1\u0000" + "2\u0000" + name
    else "1\u0000" + "1\u0000" + name;

  sortSiblingNames = attrs:
    builtins.sort (
      a: b: (siblingSortKey a attrs.${a}) < (siblingSortKey b attrs.${b})
    ) (pubNames attrs);

  getNested = pathList: attrs:
    if pathList == []
    then attrs
    else if builtins.isAttrs attrs && builtins.hasAttr (builtins.head pathList) attrs
    then getNested (builtins.tail pathList) attrs.${builtins.head pathList}
    else null;

  toSafeValue = v: let
    r = builtins.tryEval v;
    val =
      if r.success
      then r.value
      else null;
    t = builtins.typeOf val;
  in
    if t == "null" || t == "bool" || t == "int" || t == "float" || t == "string"
    then val
    else if t == "list"
    then map toSafeValue val
    else if t == "set"
    then
      builtins.listToAttrs (
        map (
          k: {
            name = k;
            value = toSafeValue val.${k};
          }
        ) (builtins.attrNames val)
      )
    else null;

  # Path→string ONLY here (not in toSafeValue), so types.path defaults/currents stay null.
  scriptOf = s:
    if builtins.isPath s
    then toString s
    else if builtins.isString s
    then s
    else null;

  toHelperMeta = h:
    if !(builtins.isAttrs h)
    then null
    else let
      kind = tryOr "" (h.kind or "");
      script = scriptOf (h.script or null);
      inputs = tryOr [] (h.inputs or []);
    in
      if kind == "" || script == null
      then null
      else {
        id = tryOr "unnamed" (h.id or "unnamed");
        inherit kind;
        label = tryOr "Generate" (h.label or "Generate");
        description = tryOr "" (h.description or "");
        apply = tryOr "set" (h.apply or "set");
        inherit script;
        inputs = map (
          i: {
            name = i.name or "";
            type = i.type or "str";
            label = i.label or (i.name or "");
            required = tryOr true (i.required or true);
            placeholder = tryOr "" (i.placeholder or "");
            default = toSafeValue (i.default or null);
            values = tryOr null (i.values or null);
          }
        ) (builtins.filter (i: builtins.isAttrs i && (i.name or "") != "") inputs);
      };

  typeNameOf = t: let
    n0 = tryOr "" (
      if builtins.isAttrs t && builtins.hasAttr "name" t
      then t.name
      else ""
    );
    rawName =
      if n0 == "string"
      then "str"
      else n0;
  in
    if rawName == "unsignedInt16"
    then "port"
    else if
      rawName
      == "intBetween"
      || rawName == "unsignedInt"
      || rawName == "positiveInt"
      || rawName == "signedInt8"
      || rawName == "signedInt16"
      || rawName == "signedInt32"
      || rawName == "unsignedInt8"
      || rawName == "unsignedInt32"
    then "int"
    else if rawName == "numberBetween" || rawName == "numberNonnegative"
    then "float"
    else if rawName == "lazyAttrsOf"
    then "attrsOf"
    # types.strMatching embeds the regex in `name`.
    else if builtins.substring 0 11 rawName == "strMatching"
    then "strMatching"
    else rawName;

  callGetSubOptions = t: prefix:
    tryOr {} (
      if builtins.isAttrs t && builtins.hasAttr "getSubOptions" t
      then t.getSubOptions prefix
      else {}
    );

  # One option's record without its current value (also the field schema inside widgets).
  baseRecord = path: o: ui: inherits: let
    ti = applyChoicesToType (getTypeInfo (tryOr {} (o.type or {}))) (tryOr null (
      if ui == null
      then null
      else ui.choices or null
    ));
  in
    {
      name = path;
      type = ti;
      typeLabel = typeLabel ti;
      default = toSafeValue (o.default or null);
      description = tryOr "" (o.description or "");
      example = toSafeValue (o.example or null);
      internal = false;
      readOnly = tryOr false (o.readOnly or false);
      current = null;
      rank = tryOr null (o.rank or null);
      helper = toHelperMeta (o.helper or null);
      # lib.neo.mkSecretOption: masked in the form (nix/lib/secrets.nix).
      secret = tryOr false (o.secret or false);
      inherit ui;
    }
    // optAttr (inherits != null) "inherits" (removeAttrs inherits ["value"]);

  # Element schema of attrsOf/listOf submodules: plain nested submodules expand to dotted
  # names, in the main walk's sibling order.
  mkFieldRecords = t: let
    walkF = pathList: o:
      if isOption o
      then
        if tryOr false (o.internal or false)
        then []
        else let
          ot = tryOr {} (o.type or {});
          childSet =
            if typeNameOf ot == "submodule"
            then callGetSubOptions ot pathList
            else {};
        in
          if childSet != {}
          then walkF pathList childSet
          else [(baseRecord (builtins.concatStringsSep "." pathList) o (toUiMeta (o.ui or null)) (inheritsMeta o))]
      else if builtins.isAttrs o
      then builtins.concatLists (map (k: walkF (pathList ++ [k]) o.${k}) (sortSiblingNames o))
      else [];
  in
    walkF [] (callGetSubOptions t []);

  # coercedTo (old form accepted on read) is edited as its final type.
  getTypeInfo = t0: let
    t =
      if typeNameOf t0 == "coercedTo"
      then tryOr t0 (t0.nestedTypes.finalType or t0)
      else t0;
    n = typeNameOf t;
    nested = tryOr {} (t.nestedTypes or {});
    elemT = tryOr null (nested.elemType or null);
    elemInfo =
      if builtins.isAttrs elemT
      then getTypeInfo elemT
      else null;
    functor = tryOr {} (t.functor or {});
    fName = tryOr "" (functor.name or "");
    fPayload = tryOr null (functor.payload or null);
    desc = tryOr "" (t.description or "");
    bounds = let
      base =
        if fName == "between" && builtins.isAttrs fPayload
        then {
          min = fPayload.lo or null;
          max = fPayload.hi or null;
        }
        else {};
      m = builtins.match ".*between ([0-9]+) and ([0-9]+).*" desc;
      bDesc =
        if builtins.isList m && builtins.length m >= 2
        then {
          min = builtins.fromJSON (builtins.elemAt m 0);
          max = builtins.fromJSON (builtins.elemAt m 1);
        }
        else {};
      bSpecial =
        if
          builtins.match ".*unsigned integer, meaning >=0.*" desc
          != null
          || builtins.match ".*nonnegative.*" desc != null
        then {min = 0;}
        else if builtins.match ".*positive integer, meaning >0.*" desc != null
        then {min = 1;}
        else {};
    in
      if bDesc != {}
      then bDesc
      else if bSpecial != {}
      then bSpecial
      else base;
    enumVals =
      if fName == "enum"
      then
        if builtins.isList fPayload
        then fPayload
        else if builtins.isAttrs fPayload && builtins.hasAttr "values" fPayload && builtins.isList (fPayload.values or null)
        then fPayload.values
        else null
      else null;
  in
    if n == "nullOr"
    then {
      kind = "nullOr";
      elem = elemInfo;
    }
    else if n == "listOf"
    then {
      kind = "listOf";
      elem = elemInfo;
    }
    else if n == "attrsOf"
    then {
      kind = "attrsOf";
      elem = elemInfo;
    }
    else if n == "submodule"
    then {
      kind = "submodule";
      fields = mkFieldRecords t;
    }
    else if n == "port"
    then (bounds // {kind = "port";})
    else if n == "int"
    then (bounds // {kind = "int";})
    else if n == "float"
    then (bounds // {kind = "float";})
    else if n == "bool"
    then {kind = "bool";}
    else if n == "str"
    then {kind = "str";}
    else if n == "path"
    then {kind = "path";}
    else if n == "strMatching" || fName == "strMatching"
    then let
      pat =
        if builtins.isAttrs fPayload && builtins.hasAttr "pattern" fPayload
        then fPayload.pattern
        else if builtins.typeOf fPayload == "string"
        then fPayload
        else let
          m = builtins.match "string matching the pattern (.*)" desc;
        in
          if builtins.isList m && builtins.length m >= 1
          then builtins.elemAt m 0
          else null;
    in {
      kind = "strMatching";
      pattern = pat;
    }
    else if n == "enum"
    then {
      kind = "enum";
      values = enumVals;
    }
    # types.lines / commas / separatedString: definitions are joined with the separator.
    else if n == "separatedString"
    then {
      kind = "separatedString";
      separator =
        if builtins.isAttrs fPayload && builtins.isString (fPayload.sep or null)
        then fPayload.sep
        else if builtins.isString fPayload
        then fPayload
        else "\n";
    }
    else {
      kind =
        if n == ""
        then "any"
        else n;
    };

  typeLabel = info: let
    k = info.kind or "any";
    e = info.elem or null;
    subL =
      if builtins.isAttrs e
      then typeLabel e
      else "any";
  in
    if k == "nullOr"
    then "null or ${subL}"
    else if k == "listOf"
    then "list of ${subL}"
    else if k == "attrsOf"
    then "attrs of ${subL}"
    else if k == "submodule"
    then "submodule"
    else if k == "port"
    then "port"
    else if k == "int" || k == "float"
    then let
      lo = info.min or null;
      hi = info.max or null;
    in
      if lo != null && hi != null
      then "${k} (${toString lo}-${toString hi})"
      else if lo != null
      then "${k} (>=${toString lo})"
      else if hi != null
      then "${k} (<=${toString hi})"
      else k
    else if k == "enum"
    then "enum"
    else if k == "separatedString"
    then
      if (info.separator or "\n") == "\n"
      then "lines"
      else "list separated by \"${info.separator}\""
    else if k == "strMatching"
    then let
      p = info.pattern or null;
    in
      if p != null && p != ""
      then "str matching ${p}"
      else "strMatching"
    else k;

  # Named lists for ui.choices = "<name>"; never hardcode service paths here.
  choiceProviders = {
    authApps = let
      names = builtins.filter (
        n:
          n
          != "tinyauth"
          && (tryOr false (configServices.${n}.enabled or false))
          && (tryOr false (configServices.${n}.auth.enabled or false))
      ) (builtins.attrNames configServices);
    in
      builtins.sort (a: b: a < b) names;
  };

  resolveChoices = choices:
    if choices == null
    then null
    else if builtins.isList choices
    then choices
    else if builtins.isString choices && builtins.hasAttr choices choiceProviders
    then choiceProviders.${choices}
    else null;

  applyChoicesToType = ti: choices: let
    vals = resolveChoices choices;
  in
    if vals == null
    then ti
    else
      ti
      // {
        values = vals;
      };

  # choices are resolved into type.values; the name is kept for the JS.
  toUiMeta = u:
    if !(builtins.isAttrs u)
    then null
    else let
      widget = tryOr null (u.widget or null);
      choices = u.choices or null;
      keysFromRaw = u.keysFrom or null;
      keysFrom =
        if !(builtins.isAttrs keysFromRaw)
        then null
        else {
          option = tryOr "" (keysFromRaw.option or "");
          extract = tryOr "identity" (keysFromRaw.extract or "identity");
        };
      modesRaw = u.modes or null;
      modes =
        if !(builtins.isList modesRaw)
        then null
        else
          map (
            m:
              if !(builtins.isAttrs m)
              then null
              else
                {
                  id = tryOr "" (m.id or "");
                  label = tryOr "" (m.label or "");
                  active = tryOr [] (m.active or []);
                }
                // optAttr ((m.listLabel or null) != null) "listLabel" m.listLabel
                // optAttr ((m.hintEmpty or null) != null) "hintEmpty" m.hintEmpty
                // optAttr ((m.hintFilled or null) != null) "hintFilled" m.hintFilled
                // optAttr ((m.badge or null) != null) "badge" m.badge
          ) (builtins.filter builtins.isAttrs modesRaw);
      saveRaw = u.save or null;
      save =
        if !(builtins.isAttrs saveRaw)
        then null
        else {
          pruneEmptyEntries = tryOr false (saveRaw.pruneEmptyEntries or false);
          omitIfEmpty = tryOr false (saveRaw.omitIfEmpty or false);
        };
      emptyHint = tryOr null (u.emptyHint or null);
      entryLabel = tryOr null (u.entryLabel or null);
      choiceEmptyHint = tryOr null (u.choiceEmptyHint or null);
      catalogRaw = u.catalog or null;
      catalog =
        if builtins.isList catalogRaw
        then map toSafeValue catalogRaw
        else null;
      oauthRaw = u.oauth or null;
      oauth =
        if !(builtins.isAttrs oauthRaw)
        then null
        else let
          script = scriptOf (oauthRaw.script or null);
          runAs = tryOr null (oauthRaw.runAs or null);
          envRaw = tryOr {} (oauthRaw.env or {});
          env =
            if builtins.isAttrs envRaw
            then
              builtins.listToAttrs (
                map (k: {
                  name = k;
                  value = toString envRaw.${k};
                }) (builtins.attrNames envRaw)
              )
            else {};
        in
          if script == null || script == ""
          then null
          else {inherit script env;} // optAttr (runAs != null && runAs != "") "runAs" runAs;
      group = let
        g = tryOr null (u.group or null);
      in
        if builtins.isAttrs g && (g.id or "") != ""
        then
          # A path icon stays a path (toSafeValue would null it): toJSON copies
          # it to the store and the web UI rewrites it to /service-icons/….
          toSafeValue (removeAttrs g ["icon"])
          // optAttr (builtins.isPath (g.icon or null) || builtins.isString (g.icon or null)) "icon" g.icon
        else null;
      label = tryOr null (u.label or null);
      summary = tryOr false (u.summary or false);
      choiceLabels = let
        c = tryOr null (u.choiceLabels or null);
      in
        if builtins.isAttrs c
        then toSafeValue c
        else null;
      visibleWhen = tryOr null (u.visibleWhen or null);
      emptyMeans = tryOr null (u.emptyMeans or null);
      # Drop null / empty shells so the JSON seed stays small.
      cleaned =
        optAttr (group != null) "group" group
        // optAttr (label != null && label != "") "label" label
        // optAttr summary "summary" summary
        // optAttr (choiceLabels != null) "choiceLabels" choiceLabels
        // optAttr (visibleWhen != null && visibleWhen != "") "visibleWhen" visibleWhen
        // optAttr (builtins.isString emptyMeans && emptyMeans != "") "emptyMeans" emptyMeans
        // optAttr (widget != null && widget != "") "widget" widget
        // optAttr (choices != null) "choices" choices
        // optAttr (keysFrom != null && (keysFrom.option or "") != "") "keysFrom" keysFrom
        // optAttr (modes != null && modes != []) "modes" modes
        // optAttr (save != null) "save" save
        // optAttr (emptyHint != null) "emptyHint" emptyHint
        // optAttr (entryLabel != null) "entryLabel" entryLabel
        // optAttr (choiceEmptyHint != null) "choiceEmptyHint" choiceEmptyHint
        // optAttr (catalog != null && catalog != []) "catalog" catalog
        // optAttr (oauth != null) "oauth" oauth;
    in
      if cleaned == {}
      then null
      else cleaned;

  extractKeyFromItem = extract: item: let
    s = toString item;
  in
    if extract == "beforeColon"
    then let
      m = builtins.match "([^:]+):.*" s;
    in
      if builtins.isList m && builtins.length m > 0
      then builtins.head m
      else s
    else s;

  deriveKeysFromSource = keysFrom: let
    srcName = keysFrom.option or "";
    extract = keysFrom.extract or "identity";
    srcVal = tryOr null (
      if srcName == ""
      then null
      else getNested [srcName] configRoot
    );
  in
    if srcVal == null
    then null
    else if builtins.isList srcVal
    then map (extractKeyFromItem extract) srcVal
    else if builtins.isAttrs srcVal
    then builtins.attrNames srcVal
    else null;

  pruneCurrentByKeysFrom = curVal: uiMeta:
    if uiMeta == null || !(builtins.isAttrs curVal)
    then curVal
    else let
      kf = uiMeta.keysFrom or null;
      known =
        if kf == null
        then null
        else deriveKeysFromSource kf;
    in
      if kf == null || known == null
      then curVal
      else
        builtins.listToAttrs (
          builtins.filter (x: builtins.elem x.name known) (
            map (k: {
              name = k;
              value = curVal.${k};
            }) (builtins.attrNames curVal)
          )
        );

  # attrsOf of submodules: each entry's field defaults (option.valueMeta), so the form does not
  # freeze a per-entry computed default into settings.toml on an unrelated save. The walk went
  # through getSubOptions (no real entries), so the option is looked up again in the config.
  evaluatedOptionAt = pathList: let
    go = node: ps:
      if ps == []
      then node
      else let
        set =
          if isOption node
          then tryOr {} (node.valueMeta.configuration.options or {})
          else node;
      in
        go (set.${builtins.head ps} or null) (builtins.tail ps);
  in
    tryOr null (go root pathList);

  entryDefaultsOf = ti: pathList: let
    isEntrySubmodule = (ti.kind or null) == "attrsOf" && ((ti.elem or {}).kind or null) == "submodule";
    o = evaluatedOptionAt pathList;
    attrs = tryOr null (o.valueMeta.attrs or null);
    fieldDefaults = opts:
      builtins.listToAttrs (builtins.concatMap (k: let
        f = opts.${k};
        v = tryOr null (toSafeValue f.default);
      in
        if builtins.substring 0 1 k == "_" || !(isOption f) || tryOr true (f.secret or false) || !(builtins.hasAttr "default" f) || v == null
        then []
        else [
          {
            name = k;
            value = v;
          }
        ]) (builtins.attrNames opts));
  in
    if !isEntrySubmodule || !(builtins.isAttrs attrs)
    then null
    else builtins.mapAttrs (_: m: tryOr {} (fieldDefaults m.configuration.options)) attrs;

  # lib.neo.mkInheritedOption. fromModule: a module assigns the value with mkDefault, so the
  # source's value is the real default.
  neoOptions = tryOr {} (nixos.options.neo or {});
  optionAtPath = ps: let
    go = node: rest:
      if rest == []
      then node
      else let
        set =
          if isOption node
          then callGetSubOptions (tryOr {} (node.type or {})) []
          else node;
      in
        if builtins.isAttrs set && builtins.hasAttr (builtins.head rest) set
        then go set.${builtins.head rest} (builtins.tail rest)
        else null;
  in
    tryOr null (go neoOptions ps);
  inheritsMeta = o: let
    raw = tryOr null (o.inherits or null);
    srcPath = tryOr "" (raw.path or "");
    ps = splitPath srcPath;
    src = optionAtPath ps;
    srcLabel = tryOr null ((src.ui or {}).label or null);
    label = tryOr null (raw.label or srcLabel);
    fromModule = tryOr false (raw.fromModule or false);
  in
    if !(builtins.isAttrs raw) || srcPath == ""
    then null
    else
      {path = srcPath;}
      // optAttr (builtins.isString label && label != "") "label" label
      // (
        if fromModule
        then {
          fromModule = true;
          value = toSafeValue (getNested ps neoConfig);
        }
        else {}
      );

  # `group` is the nearest declared ui.group (own or ancestor).
  mkOptionRecord = group: path: o: let
    uiOwn = toUiMeta (o.ui or null);
    uiMeta =
      if group == null || (uiOwn != null && (uiOwn.group or null) != null)
      then uiOwn
      else
        (
          if uiOwn == null
          then {}
          else uiOwn
        )
        // {inherit group;};
    inherits = inheritsMeta o;
    base = baseRecord path o uiMeta inherits;
    curPath =
      if path == ""
      then []
      else splitPath path;
    curVal =
      pruneCurrentByKeysFrom (tryOr null (
        if curPath == []
        then null
        else getNested curPath configRoot
      ))
      uiMeta;
    entryDefaults = tryOr null (entryDefaultsOf base.type curPath);
  in
    base
    // {
      default =
        if inherits != null && (inherits.fromModule or false)
        then inherits.value
        else base.default;
      current = toSafeValue curVal;
    }
    // optAttr (entryDefaults != null) "entryDefaults" entryDefaults;

  # Flat form list: plain submodules expand to dotted children placed by the parent's rank;
  # listOf / attrsOf stay one field (element schema on type.elem); ui.group is inherited.
  walk = group: pathList: o: let
    path =
      if pathList == []
      then ""
      else builtins.concatStringsSep "." pathList;
  in
    if isOption o
    then let
      internal = tryOr false (o.internal or false);
    in
      if internal
      then []
      else let
        ownGroup = (toUiMeta (o.ui or null)).group or null;
        g =
          if ownGroup != null
          then ownGroup
          else group;
        t = tryOr null (o.type or null);
        tn = typeNameOf (tryOr {} t);
        subSet = callGetSubOptions (tryOr {} t) pathList;
        widgetName = tryOr "" ((o.ui or {}).widget or "");
        keepAsWidget = widgetName != "";
        expandChildren =
          tn
          != "listOf"
          && tn != "attrsOf"
          && subSet != {}
          && !keepAsWidget;
      in
        # A submodule with ui.widget stays one field for its composite editor.
        if expandChildren
        then walk g pathList subSet
        else [(mkOptionRecord g path o)]
    else if builtins.isAttrs o
    then let
      keys = sortSiblingNames o;
    in
      builtins.concatLists (map (k: walk group (pathList ++ [k]) o.${k}) keys)
    else [];

  raw = walk null [] root;

  sorted =
    builtins.filter (
      r:
        (
          (r.type.kind or null)
          != "submodule"
          || ((r.ui.widget or "") != "")
        )
        && !(builtins.match "^meta(\\..*)?$" (r.name or "") != null)
    )
    raw;

  inventory = import ./extract_plugin_inventory.nix {inherit neoFlake;};
  servicePluginIds =
    if service != null
    then inventory.owners.${service} or []
    else [];

  # icon may be a path. Leave it as a path so toJSON copies the file into the store.
  meta = tryOr {} (configRoot.meta or {});
  units = tryOr [] (configRoot.systemdUnits or []);
  timers = tryOr [] (configRoot.systemdTimers or []);
  # Units built with lib.neo.mkSetupService (unitConfig.X-Neo-Setup), for the "setup" badge.
  setupUnits = tryOr [] (let
    services = nixos.config.systemd.services;
  in
    builtins.filter (
      u:
        services ? ${u}
        && ((services.${u}.unitConfig or {})."X-Neo-Setup" or null) == "yes"
    )
    units);
  groupUnit = let
    target = "neo-${service}";
  in
    if service == null
    then null
    else if nixos.config.systemd.targets ? ${target}
    then "${target}.target"
    else null;
  containers = tryOr {} (configRoot.containers or {});
  appdata = tryOr null (configRoot.appdata or null);
  appdataRoot = tryOr null (nixos.config.neo.core.volumes.appdata or null);
in {
  meta =
    if meta == {}
    then null
    else meta;
  options = sorted;
  inherit units timers setupUnits groupUnit containers appdata appdataRoot;
  pluginIds = servicePluginIds;
  pluginInventory = inventory.plugins;
}
