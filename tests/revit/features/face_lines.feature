@faces @populate @update
Feature: Line based items on wall, floor and ceiling faces

  Background:
    Given room "01.11" has no line items and 3 level lines are drawn on its walls
    And a line is drawn on the floor and another on the ceiling of room "01.11"
    And room "01.11" is captured as the test blueprint with sheet "50H- 01.11"

  Scenario: Lines on all three kinds of face are supported
    Then no item of family "WindowShadeFlashing" is unsupported
    And the audit reads every item in place

  Scenario: An update moves a line back and adds a deleted one
    Given the positions of the lines are remembered
    And one line is moved 150 mm along itself and another is deleted by hand
    And the add-in pushes the rooms, doors and FF&E again
    When an update task is queued
    And Revit runs the queued tasks
    Then the update task completes
    And the lines are where they were

  Scenario: Populate rebuilds every line as it was
    Given the positions of the lines are remembered
    When a populate task is queued with overwrite on
    And Revit runs the queued tasks
    Then the populate task completes
    And the lines are where they were

  Scenario: A wall line moves along its wall only
    Then a wall line may be moved along its wall but neither onto another wall nor off it

  Scenario: A flipped line is captured and rebuilt flipped
    Given the first line is flipped
    And the positions of the lines are remembered
    And the changed room is pushed as a new revision
    And the pending revision is accepted
    And the room is pinned to the current revision
    And the add-in pushes the rooms, doors and FF&E again
    When a populate task is queued with overwrite on
    And Revit runs the queued tasks
    Then the populate task completes
    And the lines are where they were
