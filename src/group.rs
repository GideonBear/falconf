use crate::machine::{Machine, MachineData, machines_by_name};
use color_eyre::Result;
use color_eyre::eyre::eyre;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum Group {
    All,
    None,
    Machine(Machine),
    Custom(String),
}

impl Group {
    /// Parses a group, without checking that a custom group has machines
    pub fn parse(s: &str, machines: &IndexMap<Machine, MachineData>) -> Self {
        match s {
            "all" => Self::All,
            "none" => Self::None,
            machine_name if let Some(&machine) = machines_by_name(machines).get(machine_name) => {
                Self::Machine(machine)
            }
            s => Self::Custom(s.to_string()),
        }
    }

    pub fn parse_for_piece(s: &str, machines: &IndexMap<Machine, MachineData>) -> Result<Self> {
        let group = Self::parse(s, machines);
        if let Self::Custom(_) = group
            && group.machines(machines).next().is_none()
        {
            return Err(eyre!(
                "This group has no machines yet. Add this group to a machine first, using `falconf machines edit`."
            ));
        }
        Ok(group)
    }

    pub fn machines<'a>(
        &self,
        machines: &'a IndexMap<Machine, MachineData>,
    ) -> impl Iterator<Item = (&'a Machine, &'a MachineData)> {
        machines
            .iter()
            .filter(|&(machine, machine_data)| machine_data.in_group(*machine, self))
    }
}
