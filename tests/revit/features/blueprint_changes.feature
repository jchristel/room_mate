@blueprint @update
Feature: A room's own choices and hand edits against its blueprint

  Background:
    Given the add-in has pushed the rooms, doors and FF&E
    And the model's sheets are in the sheet library
    And room "01.11" is captured as the test blueprint with sheet "50H- 01.11"

  Scenario: A room pushed again unchanged differs in nothing
    Given the changed room is pushed as a new revision
    Then the pending revision differs in nothing
    When the pending revision is rejected

  Scenario: A nudge for one room is previewed against the room and cleared again
    When one item is nudged 300 mm for this room only
    Then the audit reads 1 item as "moved"
    When the room's own choices are cleared
    Then the audit reads every item in place

  Scenario: A copied element is surplus and one taken out of the room has moved out
    # the hook goes just across the wall, the copy stays inside the room
    Given one "Mirror_Fixed_Glass_FIBM_006" is copied -700 mm aside by hand
    And one "Hook_Bathroom_FIHR_001" is moved 400 mm by hand
    And the add-in pushes the rooms, doors and FF&E again
    Then the audit reads 1 item as "surplus"
    And the audit reads 1 item as "moved_out"

  Scenario: A deleted element is added back on its own
    When a populate task is queued with overwrite on
    And Revit runs the queued tasks
    Then the populate task completes
    Given one "Mirror_Fixed_Glass_FIBM_006" is deleted by hand
    And the add-in pushes the rooms, doors and FF&E again
    When only the "removed_by_hand" item is added back
    And Revit runs the queued tasks
    Then the update task completes
    Given the add-in pushes the rooms, doors and FF&E again
    Then the audit reads every item in place
