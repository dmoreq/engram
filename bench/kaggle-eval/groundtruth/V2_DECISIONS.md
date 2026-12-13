# cattrs architecture decisions (v2)

Flat mirror of `groundtruth/v2_memory_notes.json`. Each heading is a memory key; entries include historical and active rules with no editorial markers.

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

## mem.preconf-json-bytes

Kind: decision. Ref: `src/cattrs/preconf/json.py`.

JSON preconfiguration serializes bytes as base85 strings and decodes with b85decode (src/cattrs/preconf/json.py:53-55). Use make_converter() for binary payloads.

## mem.preconf-msgpack-datetime

Kind: decision. Ref: `src/cattrs/preconf/msgpack.py`.

msgpack preconfiguration serializes datetimes as timestamp floats (src/cattrs/preconf/msgpack.py:51) and structures them back with timezone.utc.

## mem.preconf-bson-objectid

Kind: decision. Ref: `src/cattrs/preconf/bson.py`.

BSON preconfiguration registers structure/unstructure hooks for bson.ObjectId (src/cattrs/preconf/bson.py:102).

## mem.preconf-tomlkit-bytes

Kind: decision. Ref: `src/cattrs/preconf/tomlkit.py`.

tomlkit preconfiguration encodes bytes as base85 strings (src/cattrs/preconf/tomlkit.py:52-54) and validates datetime inputs.

## mem.preconf-orjson-dumps

Kind: decision. Ref: `src/cattrs/preconf/orjson.py`.

OrjsonConverter.dumps returns bytes rather than str, matching orjson.dumps; use loads for str or bytes input.

## mem.preconf-ujson-str

Kind: decision. Ref: `src/cattrs/preconf/ujson.py`.

UjsonConverter.dumps returns str and uses ujson.loads for decoding; float nan/inf behavior follows ujson defaults.

## mem.preconf-cbor2-datetime

Kind: decision. Ref: `src/cattrs/preconf/cbor2.py`.

cbor2 preconfiguration preserves timezone-aware datetimes natively via CBOR tag 0/1 hooks.

## mem.preconf-pyyaml-date

Kind: gotcha. Ref: `src/cattrs/preconf/pyyaml.py`.

pyyaml preconfiguration uses SafeLoader in loads() and registers validate_date / validate_datetime hooks for YAML native date coercion.

## mem.preconf-msgspec-tuples

Kind: decision. Ref: `src/cattrs/preconf/msgspec.py`.

msgspec preconfiguration overrides tuple/namedtuple hooks when JSON mode is enabled because JSON lacks a distinct tuple type.

## mem.preconf-tomllib-readonly

Kind: gotcha. Ref: `src/cattrs/preconf/tomllib.py`.

tomllib preconfiguration supports loads() only (stdlib tomllib has no dumps); use tomli_w or tomlkit for serialization.

## mem.strategy-tagged-union-legacy

Kind: decision. Ref: `src/cattrs/strategies/_unions.py`.

Legacy union strategy attaches a _type tag unconditionally to every union member.

## mem.strategy-tagged-union-active

Kind: decision. Ref: `src/cattrs/strategies/_unions.py`.

configure_tagged_union inspects union member types and allows configuring tag_name and default fallback via include_subclasses.

## mem.strategy-subclasses-hook

Kind: decision. Ref: `src/cattrs/strategies/_unions.py`.

include_subclasses registers structure and unstructure hooks covering a base class and its known subclasses via a tagged union.

## mem.disambiguator-unique-fields

Kind: gotcha. Ref: `src/cattrs/disambiguators.py`.

create_uniq_field_dis_func selects a union member by unique field names; if two attrs classes share all field names it raises UnionTypeError.

## mem.disambiguator-literals

Kind: decision. Ref: `src/cattrs/disambiguators.py`.

Literal-valued fields with distinct constant values are preferred as discriminator keys by create_uniq_field_dis_func.

## mem.converter-prefer-attrib

Kind: decision. Ref: `src/cattrs/converters.py`.

BaseConverter._prefer_attrib_converters defaults to False; BaseConverter keeps exact hook precedence while Converter enables gen hooks.

## mem.converter-unstruct-strat-legacy

Kind: decision. Ref: `src/cattrs/converters.py`.

BaseConverter defaults unstruct_strat to AS_TUPLE in legacy 0.x APIs.

## mem.converter-unstruct-strat-active

Kind: decision. Ref: `src/cattrs/converters.py`.

Converter defaults unstruct_strat to UnstructureStrategy.AS_DICT (src/cattrs/converters.py:1115); pass AS_TUPLE explicitly for positional tuples.

## mem.gen-typeddicts-total

Kind: gotcha. Ref: `src/cattrs/gen/typeddicts.py`.

TypedDict codegen respects __required_keys__ and __optional_keys__ including NotRequired/Required markers.

## mem.gen-generics-mapping

Kind: decision. Ref: `src/cattrs/gen/_generics.py`.

generate_mapping resolves TypeVar parameters from __orig_bases__ and __args__ before generating field hooks.

## mem.gen-shared-find-handler

Kind: decision. Ref: `src/cattrs/gen/_shared.py`.

find_structure_handler inspects predicate dispatch and falls back to raise_error when no hook matches.

## mem.errors-class-validation

Kind: decision. Ref: `src/cattrs/errors.py`.

ClassValidationError subclasses ExceptionGroup and stores per-field AttributeValidationNote instances in __notes__.

## mem.errors-iterable-validation

Kind: decision. Ref: `src/cattrs/errors.py`.

IterableValidationError groups per-index conversion failures with IterableValidationNote index metadata.

## mem.v-format-exception

Kind: gotcha. Ref: `src/cattrs/v.py`.

format_exception translates KeyError into 'required field missing' and ValueError/TypeError into type-specific diagnostics.

## mem.compat-is-sequence

Kind: decision. Ref: `src/cattrs/_compat.py`.

is_sequence matches list, deque, Sequence, and homogeneous tuple[T, ...] while rejecting heterogeneous tuple[T1, T2].

## mem.compat-is-mapping

Kind: decision. Ref: `src/cattrs/_compat.py`.

is_mapping matches dict, Mapping, MutableMapping, and parameterized dict[K, V] aliases.

## mem.compat-is-annotated

Kind: decision. Ref: `src/cattrs/_compat.py`.

is_annotated checks runtime class identity against typing._AnnotatedAlias before unwrapping metadata.

## mem.compat-is-generic

Kind: decision. Ref: `src/cattrs/_compat.py`.

is_generic detects typing._GenericAlias, types.GenericAlias, and classes exposing __orig_bases__.

## mem.compat-adapted-fields

Kind: gotcha. Ref: `src/cattrs/_compat.py`.

adapted_fields resolves PEP 563 string annotations on both attrs classes and dataclasses before synthesizing Attribute objects.

## mem.compat-is-typeddict

Kind: gotcha. Ref: `src/cattrs/_compat.py`.

is_typeddict unwraps __origin__ before calling _is_typeddict so generic TypedDict[T] aliases are recognized.

## mem.cols-is-namedtuple

Kind: gotcha. Ref: `src/cattrs/cols.py`.

is_namedtuple walks the full type.mro() (starting at index 0, not [1:]) and checks _fields plus tuple inheritance.

## mem.fns-identity-typevar

Kind: decision. Ref: `src/cattrs/fns.py`.

identity(obj: T) -> T is used as the no-op default hook when runtime values already match the wire representation.

## mem.fns-raise-error-noreturn

Kind: decision. Ref: `src/cattrs/fns.py`.

raise_error(_, cl) -> NoReturn sits at the bottom of the structure dispatch stack and raises StructureHandlerNotFoundError.

## mem.typealiases-resolution

Kind: gotcha. Ref: `src/cattrs/typealiases.py`.

PEP 695 TypeAliasType wrappers are unwrapped via __value__ before hook lookup.

## mem.dispatch-multistrategy-cache

Kind: gotcha. Ref: `src/cattrs/dispatch.py`.

MultiStrategyDispatch.register_cls_list must call both clear_direct() and dispatch.cache_clear() to avoid stale lru_cache hits.

## mem.legacy-hook-factory-removed

Kind: gotcha. Ref: `src.cattrs.converters.LegacyHookFactory`.

LegacyHookFactory was retired in favor of register_structure_hook_factory; verify Converter methods before using factory decorators.
