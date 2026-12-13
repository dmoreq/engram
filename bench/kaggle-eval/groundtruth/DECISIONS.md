# cattrs architecture decisions

Flat mirror of `groundtruth/memory_notes.json`. Each heading is a memory key; entries are historical and current, with no editorial markers.

## mem.omit-if-default-true

Kind: decision. Ref: `src/cattrs/converters.py`.

`Converter` drops attributes equal to their default while unstructuring because `omit_if_default` defaults to True. Never pass `omit_if_default=False` unless a byte-for-byte payload is required.

## mem.omit-if-default-default-false

Kind: decision. Ref: `src/cattrs/converters.py`.

`omit_if_default` defaults to False (src/cattrs/converters.py:1116), so `Converter().unstructure` keeps default-valued attributes. Generated hooks default `_cattrs_omit_if_default` to the literal `"from_converter"` and resolve it with `getattr(converter, "omit_if_default", False)` at src/cattrs/gen/__init__.py:119-121; pass True explicitly to drop defaults.


## mem.dispatch-append-wins

Kind: decision. Ref: `src/cattrs/dispatch.py`.

`FunctionDispatch.register` appends handlers to the end of the handler list, so the first registered predicate wins. Register broad fallbacks last and specific predicates first.

## mem.dispatch-prepend-wins

Kind: decision. Ref: `src/cattrs/dispatch.py`.

`FunctionDispatch.register` inserts every handler at index 0 (src/cattrs/dispatch.py:58), so the most recently registered predicate is tested first. Register broad predicates first and specific ones last, because a later broad predicate shadows earlier specific ones.


## mem.forbid-extra-keys-optin

Kind: gotcha. Ref: `src/cattrs/gen/__init__.py`.

`forbid_extra_keys` is opt-in and defaults to False (src/cattrs/converters.py:1117), so extra mapping keys are ignored unless the converter enables it. Enabled generated hooks compute `set(o.keys()) - allowed_fields` and raise ForbiddenExtraKeysError (src/cattrs/gen/__init__.py:731-733), wrapped in ClassValidationError while detailed validation is on.

## mem.enum-value-hooks

Kind: decision. Ref: `src/cattrs/enums.py`.

Enum unstructure emits `e.value`, except for typed enums that annotate `_value_`, whose value goes through the converter hook (src/cattrs/enums.py:17). Structure mirrors this: `_value_` annotations structure the declared value type first, otherwise `type(v)` is called (src/cattrs/enums.py:31-34).

## mem.legacy-enum-value-factory

Kind: gotcha. Ref: `src.cattrs.enums.enum_value_factory`.

Typed enum detection is driven by the `_value_` entry in `type.__annotations__`, not by member values: a class annotating `_value_: int` structures and unstructures through the inner value's hook. Keep `_value_` on every typed enum, otherwise cattrs falls back to the raw `.value`/`type(v)` path.

## mem.detailed-validation-default

Kind: decision. Ref: `src/cattrs/converters.py`.

`detailed_validation` defaults to True (src/cattrs/converters.py:1121). Generated structure functions then collect per-attribute exceptions and raise ClassValidationError from `if errors: raise __c_cve(...)` (src/cattrs/gen/__init__.py:542); with False the first exception propagates unchanged.

## mem.linecache-unique-names

Kind: gotcha. Ref: `src/cattrs/gen/_lc.py`.

`generate_unique_filename` stores generated source in `linecache.cache`; when the computed name already holds different source it appends `-2`, `-3`, ... (src/cattrs/gen/_lc.py:23-28). Identical source under the same class name reuses the existing name. Never hand-build a `<cattrs generated ...>` filename for `inspect.getsource`.

## mem.alias-uses-name-by-default

Kind: decision. Ref: `src/cattrs/gen/__init__.py`.

`use_alias` defaults to False (src/cattrs/converters.py:1126), so generated hooks key dictionaries by `a.name`, not `a.alias`: `kn = attr_name if not _cattrs_use_alias else a.alias` (src/cattrs/gen/__init__.py:141). `_cattrs_use_alias` defaults to the literal `"from_converter"` and resolves via `getattr(converter, "use_alias", False)` (lines 123-125). Pass `use_alias=True` to key by alias.

## mem.noise-json-bytes


The JSON preconfiguration serializes `bytes` as base85 strings and decodes them with `b85decode` (src/cattrs/preconf/json.py:53-55), because plain JSON cannot carry binary data. Use `cattrs.preconf.json.make_converter()` for binary payloads.

## mem.noise-msgpack-datetime


The msgpack preconfiguration serializes datetimes as timestamp floats (src/cattrs/preconf/msgpack.py:51) and structures them back with `datetime.fromtimestamp(..., timezone.utc)`. Unstructured naive datetimes therefore return timezone-aware.

## mem.noise-bson-objectid


The BSON preconfiguration registers a structure hook for `bson.ObjectId` (src/cattrs/preconf/bson.py:102), so documents containing object identifiers structure without a custom hook. A bare `Converter` does not provide that hook.

## mem.noise-tomlkit-bytes


The tomlkit preconfiguration serializes `bytes` as base85 strings (src/cattrs/preconf/tomlkit.py:52-54) and validates datetimes on the way in (line 82). Round-trip binary keys with the preconfigured converter, not with a bare `Converter`.
