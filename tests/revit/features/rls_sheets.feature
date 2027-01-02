@rls
Feature: Room layout sheets from the layout tool

  Background:
    Given the add-in has pushed the rooms, doors and FF&E
    And the model has room layout sheet settings with a schedule for room "01.06"
    And the model's sheets are in the sheet library
    # the tag rules come with a blueprint's push: without one the sheet has only a handful of tags
    And room "01.11" is captured as the test blueprint with sheet "50H- 01.11"

  Scenario: A sheet is made for a room
    Given no test sheet or test view exists
    When a room layout sheet for room "01.11" is queued from library sheet "50H- 01.11" with overwrite off
    And Revit runs the queued tasks
    Then the sheet task completes
    And sheet "T1-01.11" holds 18 tags

  Scenario: A sheet that exists is not made again
    Given room "01.11" has a sheet made from library sheet "50H- 01.11"
    And the sheets, views and elevation markers are counted
    When a room layout sheet for room "01.11" is queued from library sheet "50H- 01.11" with overwrite off
    And Revit runs the queued tasks
    Then the sheet task is aborted
    And the task says "sheet T1-01.11 already exists"
    And sheet "T1-01.11" is still the same sheet
    And the view and elevation marker counts are unchanged

  Scenario: Overwrite replaces the sheet and leaves nothing behind
    Given room "01.11" has a sheet made from library sheet "50H- 01.11"
    And the sheets, views and elevation markers are counted
    When a room layout sheet for room "01.11" is queued from library sheet "50H- 01.11" with overwrite on
    And Revit runs the queued tasks
    Then the sheet task completes
    And sheet "T1-01.11" is a new sheet
    And sheet "T1-01.11" holds 18 tags
    And the view and elevation marker counts are unchanged

  Scenario: Views left on no sheet are replaced with overwrite
    Given room "01.11" has a sheet made from library sheet "50H- 01.11"
    And only the sheets are deleted, their views are kept
    When a room layout sheet for room "01.11" is queued from library sheet "50H- 01.11" with overwrite on
    And Revit runs the queued tasks
    Then the sheet task completes
    And sheet "T1-01.11" holds 18 tags

  Scenario: A view on another sheet is never replaced
    Given room "01.11" has a sheet made from library sheet "50H- 01.11"
    And view "T1 01.11 PLAN" is moved to a sheet of another number
    And the sheets, views and elevation markers are counted
    When a room layout sheet for room "01.11" is queued from library sheet "50H- 01.11" with overwrite on
    And Revit runs the queued tasks
    Then the sheet task is aborted
    And the task says "on a sheet this task does not replace"
    And sheet "T1-01.11" is still the same sheet
    And the view and elevation marker counts are unchanged

  Scenario: A rebuild that fails keeps the old sheet
    Given no test sheet or test view exists
    And room "01.11" has a sheet made from library sheet "50H- 01.11"
    And the sheets, views and elevation markers are counted
    When a room layout sheet for room "01.11" is queued from library sheet "50H- 01.11" with overwrite on
    And Revit runs the queued tasks and the sheet writer fails at its "_schedule" step
    Then the sheet task fails
    And sheet "T1-01.11" is still the same sheet
    And the view and elevation marker counts are unchanged

  Scenario: A sheet of two rooms is made, refused and replaced
    Given no test sheet or test view exists
    When a sheet of rooms "01.05" and "01.06" is queued from library sheet "50H- 01.11" with overwrite off
    And Revit runs the queued tasks
    Then the set task completes
    Given the sheets, views and elevation markers are counted
    When a sheet of rooms "01.05" and "01.06" is queued from library sheet "50H- 01.11" with overwrite off
    And Revit runs the queued tasks
    Then the set task is aborted
    And sheet "T1-01.05" is still the same sheet
    When a sheet of rooms "01.05" and "01.06" is queued from library sheet "50H- 01.11" with overwrite on
    And Revit runs the queued tasks
    Then the set task completes
    And sheet "T1-01.05" is a new sheet
    And the view and elevation marker counts are unchanged
