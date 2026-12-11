## ADDED Requirements

### Requirement: Submit a goal to the Architect over MCP

Repo City SHALL provide local MCP tools to submit a goal and read the current feature status. A submission SHALL bind to the fresh solo live checkout and City process, persist through the existing feature planning flow, and use the selected agent provider. MCP submission SHALL leave plan approval and construction start to the user.

#### Scenario: Submit a spoken feature request

- **GIVEN** Repo City is open on a solo live checkout and the speaker's assistant can call the local MCP server
- **WHEN** the assistant calls the tool with the requested goal
- **THEN** the goal is saved and the Architect starts through the selected provider
- **AND** the current state is visible in VibePad and through MCP

#### Scenario: A request arrives for an inactive City window

- **WHEN** the request is stale or no solo live checkout is available
- **THEN** Repo City does not start planning in another checkout or process
