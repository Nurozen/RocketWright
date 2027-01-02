//! IF8 input and output of `part_place`: a custom part put into the rocket as a
//! component, or one that is there put elsewhere.

use std::collections::BTreeMap;

use rw_model::types::{Appearance, Attach, Instances, Mount, ParamValue};
use rw_model::{ID_PATTERN, MountStatus};
use rw_units::QMass;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::tools::MutationOut;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartPlaceIn {
    /// The part, as part_list names it.
    #[schemars(extend("pattern" = ID_PATTERN))]
    pub part: String,
    /// The component's id; the part's own when it is left out. When there is
    /// such a component it is changed: what is given here replaces what it
    /// has, and the rest of it stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("pattern" = ID_PATTERN))]
    pub id: Option<String>,
    /// The tube the part is in and where along it. A new component needs it.
    /// `at` or `radial` for one that is mounted takes its mount away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach: Option<Attach>,
    /// Joins a frame of the part to one of what it sits on, for a part that is
    /// not simply on the axis of its tube. With a `frame` it takes the `at` of
    /// `attach` away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount: Option<Mount>,
    /// Values for the part's parameters here, by name; those not named keep
    /// what they have, but for a name the part does not have, which goes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, ParamValue>,
    /// Several of it, round the axis or along it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instances: Option<Instances>,
    /// The mass is the volume times the density of this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// The mass of one, in place of that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass: Option<QMass>,
    /// How it looks, where the part does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<Appearance>,
    #[serde(default)]
    pub dry_run: bool,
    /// With `dry_run`: wait until the solids are checked with the part there,
    /// and return in `solids` how it would fit its tube and meet what is near
    /// it, and in `diagnostics` all the checks would say of the rocket.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub solids: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartPlaceOut {
    /// The component.
    pub id: String,
    /// False when it was there before.
    pub added: bool,
    /// Where it is now. Absent when the model does not say, because of a
    /// problem the checks name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sits: Option<PartSits>,
    /// The step, the files and the rocket's checks, as every edit has them.
    #[serde(flatten)]
    pub mutation: MutationOut,
}

/// Where a placed part is, in the rocket's axes: x aft from the nose tip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartSits {
    /// The component it is attached to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub x_fore_mm: f64,
    pub x_aft_mm: f64,
    /// How many there are.
    pub copies: u32,
    /// False while the part is not built for the values it has here: its
    /// length is not known then.
    pub built: bool,
    /// Whether the mount holds: `invalid` when it names something that is not
    /// there, and the part is then where `attach` alone puts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount: Option<MountStatus>,
}
