@blueprint @populate @update
Feature: A blueprint against the room it came from

  Background:
    Given the add-in has pushed the rooms, doors and FF&E
    And the model's sheets are in the sheet library
    And room "01.11" is captured as the test blueprint with sheet "50H- 01.11"

  Scenario: The captured room reads as the blueprint
    Then the audit reads every item in place

  Scenario: Populate is refused on a room with content unless overwrite is on
    When a populate task is queued with overwrite off
    And Revit runs the queued tasks
    Then the populate task is aborted
    And the task says "already has content"
    When a populate task is queued with overwrite on
    And Revit runs the queued tasks
    Then the populate task completes
    Given the add-in pushes the rooms, doors and FF&E again
    Then the audit reads every item in place

  Scenario: An element moved by hand is kept, undone and moved back
    Given one "Mirror_Fixed_Glass_FIBM_006" is moved -200 mm by hand
    And the add-in pushes the rooms, doors and FF&E again
    Then the audit reads 1 item as "moved"
    When the "moved" item is kept where it is
    Then the audit reads 0 items as "moved"
    When that choice is undone
    Then the audit reads 1 item as "moved"
    When an update task is queued
    And Revit runs the queued tasks
    Then the update task completes
    Given the add-in pushes the rooms, doors and FF&E again
    Then the audit reads every item in place

  Scenario: An element a task placed and a person deleted stays deleted
    When a populate task is queued with overwrite on
    And Revit runs the queued tasks
    Then the populate task completes
    Given one "Mirror_Fixed_Glass_FIBM_006" is deleted by hand
    And the add-in pushes the rooms, doors and FF&E again
    Then the audit reads 1 item as "removed_by_hand"
    When the "removed_by_hand" item is left out of this room
    Then the audit reads 0 items as "removed_by_hand"
    When that choice is undone
    Then the audit reads 1 item as "removed_by_hand"

  Scenario: A change to the source room becomes a new revision
    Given one "Hook_Bathroom_FIHR_001" is moved -200 mm by hand
    And the changed room is pushed as a new revision
    And the pending revision is rejected
    Then the blueprint is at revision 1
    Given the changed room is pushed as a new revision
    And the pending revision is accepted
    Then the blueprint is at revision 2
    When the room is pinned to the current revision
    Then the audit reads 0 items as "moved"
